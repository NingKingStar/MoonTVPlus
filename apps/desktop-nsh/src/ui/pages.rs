//! The product pages: connect, home, search, detail, favorites, history and
//! settings. The player lives in `player.rs` because it owns the video.

use nsh_core::{element::input, prelude::*};

use crate::{
    demo,
    discover::{self, AnimeTab, Item, MediaKind},
    model::{Candidate, FavoriteEntry, ProgressEntry, Work, format_time, percent_label},
    source_browse,
    state::{
        self, DiscoverState, DuanjuState, LoadPhase, Route, SearchState, SourceBrowseState,
        ToastTone,
    },
    ui::{
        icons::{Icon, icon},
        theme::*,
        widgets::{
            Btn, button, button_enabled, chip, demo_chip, empty_state, field_label, poster,
            poster_thumb, preview_art, progress_bar, section_header, switch, work_card,
        },
    },
};

#[path = "account_page.rs"]
pub mod account_page;
#[path = "acg_resources.rs"]
mod acg_resources;
#[path = "admin_access_page.rs"]
pub mod admin_access_page;
#[path = "admin_catalog_page.rs"]
pub mod admin_catalog_page;
#[path = "admin_document_page.rs"]
pub mod admin_document_page;
#[path = "admin_page.rs"]
pub mod admin_page;
#[path = "admin_scripts_page.rs"]
pub mod admin_scripts_page;
#[path = "admin_settings.rs"]
pub mod admin_settings;
#[cfg(moontv_trial_media)]
#[path = "audio_controls.rs"]
pub mod audio_controls;
#[path = "cast_controls.rs"]
pub mod cast_controls;
#[path = "catalog_pages.rs"]
pub mod catalog_pages;
#[path = "channel_settings.rs"]
mod channel_settings;
#[path = "chat_page.rs"]
pub mod chat_page;
#[path = "editorial.rs"]
pub mod editorial;
#[path = "home_cache.rs"]
mod home_cache;
#[path = "home_curation.rs"]
pub mod home_curation;
#[path = "home_shelves.rs"]
mod home_shelves;
#[path = "live_page.rs"]
pub mod live_page;
#[path = "media_route_controls.rs"]
pub mod media_route_controls;
#[path = "offline_page.rs"]
pub mod offline_page;
#[path = "quality_controls.rs"]
pub mod quality_controls;
#[path = "room_page.rs"]
pub mod room_page;
#[path = "server_download_page.rs"]
pub mod server_download_page;
#[path = "settings_cloud.rs"]
pub mod settings_cloud;
#[path = "speed_controls.rs"]
pub mod speed_controls;
#[path = "television.rs"]
pub mod television;
#[path = "work_info.rs"]
pub mod work_info;

const PAGE_PAD: f32 = 26.0;

fn page_scroll(body: impl IntoElement) -> AnyElement {
    #[derive(Clone, Default)]
    struct DiscoverOffset(f32);
    let route = state::route();
    let remember = route == state::Route::Discover;
    let home_immersive = crate::visual_preview::modern_shell() && route == state::Route::Home;
    if !home_immersive {
        super::shell::set_home_scrolled(false);
    }
    let offset = global::<DiscoverOffset>();
    let initial_y = if remember {
        offset.get_untracked().0
    } else {
        0.0
    };
    let scroll_ref = element_ref();
    set_timeout(std::time::Duration::from_millis(0), move || {
        scroll_ref.scroll_to(nsh_core::geometry::point(px(0.0), px(initial_y)), false);
    });
    scroll()
        .element_ref(&scroll_ref)
        .test_id("page-scroll")
        .on_scroll(move |e: &nsh_core::element::ScrollEvent| {
            if remember {
                offset.set(DiscoverOffset(e.offset.y.0));
            }
            if home_immersive {
                super::shell::set_home_scrolled(e.offset.y.0 > 18.0);
            }
        })
        .flex_1()
        .child(if home_immersive {
            view()
                .pb(px(36.0))
                .gap(px(24.0))
                .max_w(px(1600.0))
                .child(body)
        } else {
            view()
                .p(px(PAGE_PAD))
                .gap(px(24.0))
                .max_w(px(1520.0))
                .child(body)
        })
        .into_element()
}

fn page_head(
    title: impl Into<String> + 'static,
    subtitle: impl Into<String> + 'static,
    actions: Vec<AnyElement>,
) -> AnyElement {
    let title = title.into();
    let subtitle = subtitle.into();
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(5.0))
                .child(h1(title).number_of_lines(1).truncate())
                .child(
                    text(subtitle)
                        .text_size(px(12.0))
                        .text_color(muted())
                        .number_of_lines(2),
                ),
        )
        .children((!actions.is_empty()).then(|| {
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .children(actions)
        }))
        .into_element()
}

fn columns(min_width: f32, max: u16) -> Memo<u16> {
    computed(move || {
        let sb = if super::shell::television_layout()
            || (crate::visual_preview::modern_shell() && state::route() == Route::Discover)
        {
            0.0
        } else {
            sidebar_width()
        };
        let width = (window().width.0 - sb - PAGE_PAD * 2.0).max(320.0);
        ((width / min_width).floor() as u16).clamp(1, max)
    })
}

fn works_grid(works: Vec<Work>, min_width: f32, max: u16, progress: bool) -> AnyElement {
    let count = columns(min_width, max);
    let library = state::library();
    dynamic(move || {
        let progress_map = if progress { Some(library.get()) } else { None };
        view()
            .grid()
            .grid_cols(count.get())
            .gap(px(16.0))
            .children(works.iter().map(|work| {
                let percent = progress_map.as_ref().and_then(|lib| {
                    work.candidates.iter().find_map(|candidate| {
                        lib.progress_for(&candidate.key())
                            .map(|entry| entry.percent())
                    })
                });
                work_card(work, percent)
            }))
            .into_element()
    })
}

fn work_from_progress(entry: &ProgressEntry) -> Work {
    Work {
        title: entry.title.clone(),
        year: entry.year.clone(),
        poster: entry.poster.clone(),
        desc: String::new(),
        genres: Vec::new(),
        candidates: vec![Candidate {
            source: entry.source.clone(),
            id: entry.id.clone(),
            source_name: entry.source_name.clone(),
            title: entry.title.clone(),
            year: entry.year.clone(),
            poster: entry.poster.clone(),
            ..Candidate::default()
        }],
        weight: 0,
    }
}

fn work_from_favorite(entry: &FavoriteEntry) -> Work {
    entry.work()
}

// ------------------------------- connect --------------------------------

pub fn connect_page() -> AnyElement {
    let session = state::session();
    if session.get().guest() {
        return page_scroll(
            view()
                .gap(px(16.))
                .max_w(px(680.))
                .child(page_head(
                    "登录实例",
                    "登录后可播放账号有权观看的内容",
                    vec![button("返回浏览", Btn::Secondary, state::back)],
                ))
                .child(connect_form()),
        );
    }
    let expired = session.get().expired;
    page_scroll(
        view()
            .gap(px(26.0))
            .child(super::site_art::banner("login"))
            .child(
                view()
                    .py(px(18.0))
                    .gap(px(8.0))
                    .child(
                        text("MoonTVPlus")
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(accent())
                            .letter_spacing(px(1.6)),
                    )
                    .child(
                        text("把片库带回桌面".to_owned())
                            .text_size(px(34.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(text_color()),
                    )
                    .child(
                        text("使用 MoonTVPlus 实例账号登录，在桌面搜索并播放授权片源。".to_owned())
                            .text_size(px(13.0))
                            .text_color(muted())
                            .line_height(nsh_core::LineHeight::Multiple(1.65))
                            .max_w(px(720.0)),
                    ),
            )
            .children(expired.then(|| {
                view()
                    .p(px(12.0))
                    .rounded(px(9.0))
                    .bg(danger_tint())
                    .border_1()
                    .border_color(danger_border(0.3))
                    .child(
                        text(
                            "上一次会话已过期。重新登录后会回到同一实例与账号的本机记录。"
                                .to_owned(),
                        )
                        .text_size(px(12.0))
                        .text_color(danger()),
                    )
            }))
            .child(dynamic(|| {
                if crate::visual_preview::official() {
                    return view().max_w(px(760.0)).child(connect_card()).into_element();
                }
                if window().width.0 >= 1000.0 {
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(20.0))
                        .items_start()
                        .child(
                            view()
                                .flex_1()
                                .basis_0()
                                .min_w(px(360.0))
                                .max_w(px(760.0))
                                .child(connect_card()),
                        )
                        .child(
                            view()
                                .w(px(if crate::visual_preview::modern_shell() {
                                    340.0
                                } else {
                                    320.0
                                }))
                                .flex_shrink_0()
                                .child(demo_card()),
                        )
                        .into_element()
                } else {
                    view()
                        .gap(px(20.0))
                        .items_start()
                        .child(connect_card())
                        .child(demo_card())
                        .into_element()
                }
            })),
    )
}

pub(super) fn guest_login_dialog() -> AnyElement {
    on_key_with(
        "escape",
        nsh_core::element::KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        },
        |_| state::close_guest_login(),
    );

    let owner = state::session().get_untracked();
    let user = signal(String::new());
    let password = signal(String::new());
    let submit = move || {
        let username = user.get_untracked().trim().to_owned();
        let secret = password.get_untracked();
        if username.is_empty() || secret.is_empty() {
            state::guest_login().update(|dialog| dialog.error = "请输入本站账号和密码".into());
            return;
        }
        state::submit_login(state::session().get_untracked().base, username, secret);
    };
    let busy = || state::session().get().connecting;
    nsh_core::element::modal()
        .role(AccessibilityRole::Dialog)
        .label("登录 MoonTVPlus")
        .on_cancel(state::close_guest_login)
        .child(
            view()
                .size_full()
                .relative()
                .items_center()
                .justify_center()
                .p(px(20.))
                .child(
                    view()
                        .absolute()
                        .inset_0()
                        .bg(alpha(0x100b21, 0.58))
                        .on_press(state::close_guest_login),
                )
                .child(
                    view()
                        .w_full()
                        .max_w(px(390.))
                        .p(px(24.))
                        .gap(px(13.))
                        .rounded(px(15.))
                        .bg(surface())
                        .border_1()
                        .border_color(border())
                        .child(view().absolute().top(px(8.)).right(px(9.)).child(button(
                            "关闭",
                            Btn::Ghost,
                            state::close_guest_login,
                        )))
                        .child(
                            view()
                                .size(px(34.))
                                .rounded(px(9.))
                                .items_center()
                                .justify_center()
                                .bg(action())
                                .child(
                                    text("M")
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(on_accent()),
                                ),
                        )
                        .child(h2("登录 MoonTVPlus"))
                        .child(
                            text(owner.instance_label())
                                .number_of_lines(1)
                                .text_size(px(12.))
                                .text_color(muted()),
                        )
                        .child(
                            view().gap(px(5.)).child(field_label("本站账号")).child(
                                input()
                                    .test_id("guest-account")
                                    .label("本站账号")
                                    .auto_focus(true)
                                    .value(move || user.get())
                                    .h(px(38.))
                                    .px(px(11.))
                                    .rounded(px(8.))
                                    .bg(raised())
                                    .border_1()
                                    .border_color(border())
                                    .focus(|s| s.border_color(accent_border(0.65)))
                                    .text_color(text_color())
                                    .on_change(move |v: &str| user.set(v.to_owned()))
                                    .on_submit(move |_: &str| submit()),
                            ),
                        )
                        .child(field("本站密码", password, "", true, |_| {}, submit))
                        .child(dynamic(|| {
                            let message = state::guest_login().get().error;
                            if message.is_empty() {
                                view().into_element()
                            } else {
                                text(message)
                                    .text_size(px(12.))
                                    .text_color(danger())
                                    .into_element()
                            }
                        }))
                        .child(dynamic(move || {
                            button_enabled(
                                if busy() { "正在登录…" } else { "登录" },
                                Btn::Primary,
                                busy,
                                submit,
                            )
                        }))
                        .child(button("返回浏览", Btn::Ghost, state::close_guest_login)),
                ),
        )
        .into_element()
}

fn connect_card() -> AnyElement {
    view()
        .w_full()
        .min_w(px(390.0))
        .p(px(20.0))
        .rounded(px(RADIUS_CARD))
        .bg(surface())
        .border_1()
        .border_color(border())
        .gap(px(16.0))
        .child(
            view().gap(px(4.0)).child(h2("连接实例")).child(
                text(
                    "已预填官方实例，可改成自建地址。实例会记住，密码只用于登录，不会保存。"
                        .to_owned(),
                )
                .text_size(px(12.0))
                .text_color(muted()),
            ),
        )
        .child(connect_form())
        .into_element()
}

fn demo_card() -> AnyElement {
    view()
        .w_full()
        .min_w(px(if crate::visual_preview::modern_shell() {
            0.0
        } else {
            360.0
        }))
        .p(px(20.0))
        .rounded(px(RADIUS_CARD))
        .bg_linear_to_br()
        .gradient_from(if crate::visual_preview::modern_shell() {
            surface()
        } else {
            rgb(0x1a1a17).into()
        })
        .gradient_to(if crate::visual_preview::modern_shell() {
            raised()
        } else {
            rgb(0x11161d).into()
        })
        .border_1()
        .border_color(accent_border(0.24))
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(9.0))
                .child(
                    view()
                        .size(px(34.0))
                        .rounded(px(10.0))
                        .bg(demo_tint())
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::Film, 18.0, accent)),
                )
                .child(view().gap(px(2.0)).child(h2("演示模式")).child(demo_chip())),
        )
        .child(
            text("使用本地样片体验选集、播放和字幕；演示收藏与历史单独保存。".to_owned())
                .text_size(px(12.5))
                .text_color(muted())
                .line_height(nsh_core::LineHeight::Multiple(1.6)),
        )
        .child(
            view()
                .gap(px(7.0))
                .child(bullet("无需账号或网络，片单固定为演示数据"))
                .child(bullet("覆盖 MP4、HLS TS/fMP4、AES-128 与范围请求"))
                .child(bullet("可以随时退出，本机记录保留在独立资料中")),
        )
        .child(button(
            "进入演示模式".to_owned(),
            Btn::Primary,
            state::enter_demo,
        ))
        .into_element()
}

fn bullet(text_value: &'static str) -> AnyElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(view().size(px(4.0)).rounded_full().bg(accent()))
        .child(
            text(text_value)
                .text_size(px(12.0))
                .text_color(muted())
                .number_of_lines(1),
        )
        .into_element()
}

fn connect_form() -> AnyElement {
    let session = state::session();
    let saved = state::connect_draft().get_untracked();
    let stored = state::settings().get();
    let initial_base = if saved.instance.is_empty() {
        if session.get().base == "demo" {
            stored.instance.clone()
        } else {
            session.get().base.clone()
        }
    } else {
        saved.instance.clone()
    };
    let instance = signal(initial_base);
    let username = signal(if !saved.username.is_empty() {
        saved.username.clone()
    } else if session.get().username == "演示" {
        stored.last_username.clone()
    } else {
        session.get().username.clone()
    });
    let password = signal(saved.password.clone());
    let lifecycle = Owner::current();
    let probe_generation = signal(0u64);
    let probe_busy = signal(false);
    let legacy = signal(false);
    let browser_sign_in = signal(String::new());
    let details = signal(String::new());
    let probe = move || {
        let base = match crate::model::normalize_instance(&instance.get_untracked()) {
            Ok(v) => v,
            Err(e) => {
                details.set(e);
                return;
            }
        };
        let ticket = probe_generation.get_untracked() + 1;
        probe_generation.set(ticket);
        probe_busy.set(true);
        details.set("正在读取实例配置…".into());
        lifecycle.run(|| {
            spawn(async move {
                let result = crate::api::server_config(&base).await;
                if probe_generation.get_untracked() != ticket {
                    return;
                }
                probe_busy.set(false);
                match result {
                    Ok(v) if v["StorageType"].is_string() => {
                        super::site_art::remember(&base, &v);
                        let storage = v["StorageType"].as_str().unwrap_or("");
                        legacy.set(storage == "localstorage");
                        browser_sign_in.set(if v["EnableOIDCLogin"] == true {
                            v["OIDCButtonText"]
                                .as_str()
                                .map(str::trim)
                                .filter(|t| !t.is_empty())
                                .unwrap_or("通过身份提供方登录")
                                .chars()
                                .take(48)
                                .collect()
                        } else if v["LoginRequireTurnstile"] == true {
                            "在浏览器验证并登录".into()
                        } else {
                            String::new()
                        });
                        let features = [
                            ("LiveEnabled", "电视直播"),
                            ("WebLiveEnabled", "网络直播"),
                            ("EnableRegistration", "注册"),
                            ("EnableOfflineDownload", "实例下载"),
                            ("AIEnabled", "AI 问片"),
                            ("EnableTelegramLogin", "Telegram"),
                        ]
                        .into_iter()
                        .filter_map(|(k, label)| (v[k] == true).then_some(label))
                        .collect::<Vec<_>>();
                        let name = v["SiteName"].as_str().unwrap_or("未提供站名");
                        let version = v["Version"].as_str().unwrap_or("未提供版本");
                        let caps = if features.is_empty() {
                            "未公布启用功能".into()
                        } else {
                            features.join("、")
                        };
                        details.set(format!("{name} · {version} · {storage}\n{caps}"));
                    }
                    Ok(_) => details.set("响应缺少存储类型，请确认地址指向 MoonTVPlus 实例".into()),
                    Err(e) => details.set(e.message()),
                }
            })
        });
    };
    let login = {
        move || {
            if session.get().connecting {
                return;
            }
            let base = match crate::model::normalize_instance(&instance.get()) {
                Ok(base) => base,
                Err(why) => {
                    state::toast(why, ToastTone::Error);
                    return;
                }
            };
            let user = username.get().trim().to_owned();
            let pass = password.get();
            state::submit_login(base, user, pass);
        }
    };
    let cancel = state::cancel_login_request;
    let instance_change = move |value: &str| {
        probe_generation.set(probe_generation.get_untracked() + 1);
        legacy.set(false);
        browser_sign_in.set(String::new());
        probe_busy.set(false);
        details.set(String::new());
        let mut draft = state::connect_draft().get();
        draft.instance = value.to_owned();
        state::connect_draft().set(draft);
    };
    let username_change = move |value: &str| {
        let mut draft = state::connect_draft().get();
        draft.username = value.to_owned();
        state::connect_draft().set(draft);
    };
    let password_change = move |value: &str| {
        let mut draft = state::connect_draft().get();
        draft.password = value.to_owned();
        state::connect_draft().set(draft);
    };
    let connect_now = login;
    view()
        .gap(px(13.0))
        .child(field(
            "实例地址",
            instance,
            "https://tv.example.com 或 http://127.0.0.1:3000",
            false,
            instance_change,
            connect_now,
        ))
        .child(button_enabled(
            "查看实例信息",
            Btn::Secondary,
            move || probe_busy.get(),
            probe,
        ))
        .child(when(
            move || !details.get().is_empty(),
            move || text(move || details.get()).text_color(muted()),
        ))
        .child(when(
            move || !legacy.get(),
            move || {
                field(
                    "用户名",
                    username,
                    "固定密码实例可留空",
                    false,
                    username_change,
                    login,
                )
            },
        ))
        .child(field(
            "密码",
            password,
            "仅用于本次会话，不保存",
            true,
            password_change,
            login,
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(9.0))
                .child(when(
                    move || session.get().connecting,
                    || {
                        text("正在连接…".to_owned())
                            .text_size(px(11.5))
                            .text_color(accent())
                    },
                ))
                .child(button_enabled(
                    "连接并登录",
                    Btn::Primary,
                    move || crate::visual_preview::modern_shell() && session.get().connecting,
                    login,
                ))
                .flex_wrap()
                .children(
                    [(false, "扫码登录"), (true, "Telegram 登录")]
                        .into_iter()
                        .map(move |(telegram, label)| {
                            button_enabled(
                                label,
                                Btn::Secondary,
                                move || session.get().connecting,
                                move || match crate::model::normalize_instance(
                                    &instance.get_untracked(),
                                ) {
                                    Ok(base) => state::go(Route::ScanLogin(base, telegram)),
                                    Err(e) => state::toast(e, ToastTone::Error),
                                },
                            )
                        }),
                )
                .child(when(
                    move || !browser_sign_in.get().is_empty(),
                    move || {
                        button_enabled(
                            browser_sign_in.get(),
                            Btn::Secondary,
                            move || session.get().connecting,
                            move || match crate::model::normalize_instance(
                                &instance.get_untracked(),
                            ) {
                                Ok(base) => state::go(Route::ScanLogin(base, false)),
                                Err(e) => state::toast(e, ToastTone::Error),
                            },
                        )
                    },
                ))
                .child(button_enabled(
                    "注册账号",
                    Btn::Ghost,
                    move || session.get().connecting,
                    move || match crate::model::normalize_instance(&instance.get_untracked()) {
                        Ok(base) => state::go(Route::Register(base)),
                        Err(e) => state::toast(e, ToastTone::Error),
                    },
                ))
                .child(when(
                    move || session.get().connecting,
                    move || button("取消", Btn::Ghost, cancel),
                )),
        )
        .child(
            text("Windows 加密保存会话；本机记录按实例与账号分别恢复。".to_owned())
                .text_size(px(10.5))
                .text_color(faint())
                .line_height(nsh_core::LineHeight::Multiple(1.5)),
        )
        .into_element()
}

pub(super) fn field(
    label: &'static str,
    value: Signal<String>,
    placeholder: &'static str,
    masked: bool,
    on_change: impl Fn(&str) + 'static,
    submit: impl Fn() + 'static,
) -> AnyElement {
    view()
        .gap(px(5.0))
        .child(field_label(label))
        .child(
            input()
                .test_id(&format!("field-{label}"))
                .label(label)
                .value(move || value.get())
                .placeholder(placeholder)
                .placeholder_color(|| color(faint()))
                .text_color(text_color())
                .text_size(px(13.0))
                .h(px(38.0))
                .px(px(11.0))
                .rounded(px(8.0))
                .bg(raised())
                .border_1()
                .border_color(border())
                .focus(|s| s.border_color(accent_border(0.65)))
                .masked(masked)
                .auto_correct(false)
                .on_change(move |next: &str| {
                    value.set(next.to_owned());
                    on_change(next);
                })
                .on_submit(move |_: &str| submit()),
        )
        .into_element()
}

// -------------------------------- home ----------------------------------

pub fn home_page() -> AnyElement {
    let session = state::session();
    let library = state::library();
    let stored = state::settings();
    let demo_mode = session.get().demo();
    let connected = session.get().can_browse();
    let preview = crate::visual_preview::styled();
    let trial = crate::visual_preview::modern_shell();
    if !demo_mode && !connected {
        return page_scroll(not_connected_home());
    }
    if session.get().guest() {
        return page_scroll(
            view()
                .gap(px(20.))
                .children(crate::visual_preview::official().then(|| {
                    empty_state(
                        Icon::Search,
                        "登录后查看授权片源",
                        "未找到公开作品时，可登录后继续搜索。",
                        Some(button(
                            "登录 MoonTVPlus",
                            Btn::Primary,
                            state::open_guest_login,
                        )),
                    )
                }))
                .child(catalog_pages::home_focus())
                .child(catalog_pages::poster_library()),
        );
    }
    if trial && connected {
        return home_shelves::connected_page();
    }
    let hero_idx = signal(0_usize);
    let recent = dynamic(move || {
        let entries = library.get().continue_watching();
        let favorites = library.get().favorites.clone();
        let works = if demo_mode { demo::works() } else { Vec::new() };
        if trial && demo_mode && !works.is_empty() {
            let active_i = hero_idx.get().min(works.len().saturating_sub(1));
            let left_pad = if super::shell::television_layout() {
                PAGE_PAD
            } else {
                sidebar_width() + PAGE_PAD
            };
            return view()
                .gap(px(24.0))
                .child(catalog_pages::focus(&works, active_i, hero_idx))
                .child(
                    view()
                        .pl(px(left_pad))
                        .pr(px(PAGE_PAD))
                        .gap(px(24.0))
                        .child(trial_landscape_section(&works))
                        .child(continue_section(
                            entries,
                            !library.get().progress.is_empty(),
                        ))
                        .children((!favorites.is_empty()).then(|| {
                            view()
                                .gap(px(12.0))
                                .child(section_header(
                                    "我的收藏".to_owned(),
                                    None,
                                    Some(button("查看全部", Btn::Ghost, || {
                                        state::go(Route::Favorites)
                                    })),
                                ))
                                .child(works_grid(
                                    favorites.iter().take(5).map(work_from_favorite).collect(),
                                    195.0,
                                    5,
                                    false,
                                ))
                        }))
                        .child(
                            view()
                                .gap(px(12.0))
                                .child(section_header(
                                    "片库".to_owned(),
                                    None,
                                    Some(button("打开筛选", Btn::Ghost, state::open_discover)),
                                ))
                                .child(works_grid(works, 180.0, 5, false)),
                        ),
                )
                .into_element();
        }
        let feature = if trial {
            works
                .iter()
                .find(|work| !crate::visual_preview::art(&work.title, true).is_empty())
        } else {
            None
        };
        view()
            .gap(px(24.0))
            .children(feature.map(|work| {
                let details = work.clone();
                let resume = entries
                    .iter()
                    .find(|entry| entry.work_key == work.key())
                    .cloned();
                let label = if resume.is_some() {
                    "继续观看"
                } else {
                    "查看详情"
                };
                let open = work.clone();
                trial_banner(
                    work,
                    vec![button(label, Btn::Primary, move || {
                        if let Some(entry) = resume.as_ref() {
                            state::resume_progress(entry);
                        } else {
                            state::open_detail(open.clone(), None);
                        }
                    })]
                    .into_iter()
                    .chain((label == "继续观看").then(|| {
                        button("查看详情", Btn::Secondary, move || {
                            state::open_detail(details.clone(), None)
                        })
                    }))
                    .collect(),
                )
            }))
            .child(continue_section(
                entries,
                !library.get().progress.is_empty(),
            ))
            .children((!favorites.is_empty()).then(|| {
                view()
                    .gap(px(12.0))
                    .child(section_header(
                        "本机片单".to_owned(),
                        Some("收藏先写本机；连接实例后尝试同步，状态逐条标注".to_owned()),
                        Some(button("查看全部", Btn::Ghost, || {
                            state::go(Route::Favorites)
                        })),
                    ))
                    .child(works_grid(
                        favorites.iter().take(6).map(work_from_favorite).collect(),
                        220.0,
                        6,
                        false,
                    ))
            }))
            .children(if demo_mode {
                Some(
                    view()
                        .gap(px(12.0))
                        .child(section_header(
                            "演示片单".to_owned(),
                            (!preview).then(|| "受控媒体；每一张卡都来自本机测试片源".to_owned()),
                            (!preview).then(demo_chip),
                        ))
                        .child(
                            view()
                                .w_full()
                                .max_w(px(if trial { 750.0 } else { 1520.0 }))
                                .child(works_grid(
                                    works,
                                    if preview { 168.0 } else { 220.0 },
                                    6,
                                    false,
                                )),
                        ),
                )
            } else {
                Some(
                    view()
                        .p(px(18.0))
                        .rounded(px(RADIUS_CARD))
                        .bg(surface())
                        .border_1()
                        .border_color(border())
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(icon(Icon::Search, 20.0, accent))
                        .child(
                            view()
                                .flex_1()
                                .gap(px(2.0))
                                .child(
                                    text("发现".to_owned())
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(text_color()),
                                )
                                .child(
                                    text(
                                        "豆瓣热门、最新、高分与 Bangumi 每日放送；也可用搜索聚合所有已启用片源。"
                                            .to_owned(),
                                    )
                                    .text_size(px(11.5))
                                    .text_color(muted()),
                                ),
                        )
                        .child(button(
                            "去看看".to_owned(),
                            Btn::Secondary,
                            state::open_discover,
                        )),
                )
            })
            .into_element()
    });
    if preview {
        return page_scroll(recent);
    }
    page_scroll(
        view()
            .gap(px(22.0))
            .child(page_head(
                format!("欢迎回来，{}", session.get().account_label()),
                if demo_mode {
                    "演示资料 · 受控片源 · 与账号实例完全隔离".to_owned()
                } else {
                    "观看进度与收藏保存在当前账号的资料中".to_owned()
                },
                vec![
                    button("搜索片库".to_owned(), Btn::Primary, state::open_search),
                    button("发现".to_owned(), Btn::Secondary, state::open_discover),
                    button("设置".to_owned(), Btn::Ghost, || {
                        state::go(Route::Settings)
                    }),
                ],
            ))
            .child(recent)
            .child(
                text(move || {
                    let size = window();
                    format!(
                        "窗口 {:.0} × {:.0} pt · 自动下一集：{}",
                        size.width.0,
                        size.height.0,
                        if stored.get().auto_next { "开" } else { "关" }
                    )
                })
                .text_size(px(10.0))
                .text_color(faint()),
            ),
    )
}

fn trial_landscape_section(works: &[Work]) -> AnyElement {
    let cols = columns(270.0, 4);
    let all_cards: Vec<Work> = works.to_vec();
    let tab = signal(0_usize);
    let offset = signal(0_usize);
    let tabs: [(&'static str, &'static str); 5] = [
        ("全部", "all"),
        ("电视剧", "tv"),
        ("综艺", "show"),
        ("电影", "movie"),
        ("动漫", "anime"),
    ];
    view()
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .flex_1()
                        .items_center()
                        .gap(px(14.0))
                        .child(
                            text("重磅热播")
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(text_color()),
                        )
                        .child(view().w(px(1.0)).h(px(13.0)).bg(border()))
                        .children(tabs.into_iter().enumerate().map(|(idx, (label, _))| {
                            let active = move || tab.get() == idx;
                            view()
                                .py(px(2.0))
                                .px(px(2.0))
                                .focusable(true)
                                .focus_visible(keyboard_focus)
                                .role(AccessibilityRole::Tab)
                                .label(label)
                                .accessibility_state(move || AccessibilityState {
                                    selected: active(),
                                    ..Default::default()
                                })
                                .hover(|s| s.opacity(0.9))
                                .on_press(move || {
                                    tab.set(idx);
                                    offset.set(0);
                                })
                                .child(
                                    text(label)
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(
                                            move || {
                                                if active() { accent() } else { muted() }
                                            },
                                        ),
                                )
                                .into_element()
                        })),
                )
                .child(
                    view()
                        .h(px(26.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .focusable(true)
                        .focus_visible(keyboard_focus)
                        .role(AccessibilityRole::Button)
                        .label("换一换".to_owned())
                        .hover(|s| s.bg(hover()))
                        .on_press(move || offset.update(|v| *v += 4))
                        .child(
                            view()
                                .rotate(move || {
                                    nsh_core::geometry::Radians(
                                        (offset.get() as f32) * std::f32::consts::PI,
                                    )
                                })
                                .transition_transform()
                                .duration(|| {
                                    if crate::visual_preview::motion_enabled() {
                                        260.0_f32
                                    } else {
                                        0.0_f32
                                    }
                                })
                                .ease_out()
                                .child(icon(Icon::Refresh, 12.5, muted)),
                        )
                        .child(text("换一换").text_size(px(12.0)).text_color(muted())),
                ),
        )
        .child(dynamic(move || {
            let kind_key = tabs[tab.get().min(tabs.len() - 1)].1;
            let dir = catalog_pages::directory();
            let mut filtered: Vec<Work> = if kind_key == "all" {
                all_cards.clone()
            } else if let Some(rows) = dir.by_kind.get(kind_key).filter(|r| !r.is_empty()) {
                rows.clone()
            } else {
                let genre_hint = match kind_key {
                    "tv" => "剧",
                    "show" => "综",
                    "movie" => "影",
                    "anime" => "动",
                    _ => "",
                };
                all_cards
                    .iter()
                    .filter(|w| w.genres.iter().any(|g| g.contains(genre_hint)))
                    .cloned()
                    .collect()
            };
            if filtered.is_empty() {
                filtered = all_cards.clone();
            }
            home_curation::warm_backdrops(&filtered);
            let len = filtered.len().max(1);
            let start = offset.get() % len;
            let shown: Vec<Work> = (0..filtered.len().min(4))
                .map(|i| filtered[(start + i) % len].clone())
                .collect();
            view()
                .grid()
                .grid_cols(cols.get())
                .gap(px(16.0))
                .children(shown.iter().map(trial_landscape_card))
                .into_element()
        }))
        .into_element()
}

fn trial_landscape_card(work: &Work) -> AnyElement {
    let open = work.clone();
    let tag = work
        .genres
        .first()
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| work.year.clone());
    let count_label = format!("{} 个片源", work.candidates.len());
    let sub = work
        .candidates
        .first()
        .map(|c| c.desc.clone())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| work.genres.join(" · "));

    let card_hovered = signal(false);
    view()
        .gap(px(7.0))
        .rounded(px(9.0))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(work.title.clone())
        .on_mouse_enter(move |_: &MouseEvent| card_hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| card_hovered.set(false))
        .on_press(move || state::open_detail(open.clone(), None))
        .child(
            view()
                .w_full()
                .relative()
                .rounded(px(8.0))
                .overflow_hidden()
                .child(preview_art(work, true))
                .child(
                    view()
                        .absolute()
                        .top(px(6.0))
                        .right(px(6.0))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .bg(badge_fill())
                        .pointer_events(PointerEvents::None)
                        .child(
                            text(tag)
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xffffff)),
                        ),
                )
                .child(
                    view()
                        .absolute()
                        .left(px(0.0))
                        .right(px(0.0))
                        .bottom(px(0.0))
                        .h(px(32.0))
                        .px(px(8.0))
                        .pb(px(5.0))
                        .bg_linear_to_b()
                        .gradient_from(alpha(0x000000, 0.0))
                        .gradient_to(alpha(0x000000, 0.76))
                        .flex_row()
                        .items_end()
                        .justify_end()
                        .pointer_events(PointerEvents::None)
                        .child(
                            text(count_label)
                                .text_size(px(10.5))
                                .text_color(rgb(0xffffff)),
                        ),
                ),
        )
        .child(
            view()
                .px(px(2.0))
                .gap(px(2.0))
                .child(
                    text(work.title.clone())
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            if card_hovered.get() {
                                accent()
                            } else {
                                text_color()
                            }
                        })
                        .number_of_lines(1),
                )
                .child(
                    text(sub)
                        .text_size(px(11.5))
                        .text_color(muted())
                        .truncate()
                        .number_of_lines(1),
                ),
        )
        .into_element()
}

fn trial_banner(work: &Work, actions: Vec<AnyElement>) -> AnyElement {
    let art = crate::visual_preview::art(&work.title, true);
    view()
        .w_full()
        .min_h(px(203.0))
        .relative()
        .rounded(px(10.0))
        .overflow_hidden()
        .bg(rgb(0x101619))
        .child(
            image(art)
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ResizeMode::Cover)
                .object_bottom()
                .pointer_events(PointerEvents::None),
        )
        .child(
            view()
                .absolute()
                .inset_0()
                .bg_linear_to_r()
                .gradient_from(alpha(0x101619, 0.99))
                .gradient_via(alpha(0x101619, 0.9))
                .gradient_to(alpha(0x101619, 0.13))
                .pointer_events(PointerEvents::None),
        )
        .child(
            view()
                .p(px(24.0))
                .gap(px(12.0))
                .max_w(px(450.0))
                .child(
                    text(format!(
                        "{}  ·  {} 个片源",
                        work.year,
                        work.candidates.len()
                    ))
                    .text_size(px(13.0))
                    .text_color(rgb(0xf6f5f3)),
                )
                .child(
                    text(work.title.clone())
                        .text_size(px(38.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xf6f5f3))
                        .number_of_lines(2),
                )
                .children(
                    work.candidates
                        .first()
                        .filter(|c| !c.desc.is_empty())
                        .map(|c| {
                            text(c.desc.clone())
                                .text_size(px(13.0))
                                .text_color(rgb(0xf6f5f3))
                                .number_of_lines(2)
                        }),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(10.0))
                        .children(actions),
                ),
        )
        .into_element()
}

fn not_connected_home() -> AnyElement {
    let session = state::session();
    view()
        .gap(px(22.0))
        .child(
            view()
                .p(px(26.0))
                .rounded(px(RADIUS_CARD))
                .bg_linear_to_br()
                .gradient_from(if crate::visual_preview::modern_shell() { surface() } else { rgb(0x171b21).into() })
                .gradient_to(if crate::visual_preview::modern_shell() { bg() } else { rgb(0x0e1218).into() })
                .border_1()
                .border_color(border())
                .gap(px(14.0))
                .child(
                    text("先连接，再观看".to_owned())
                        .text_size(px(26.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(text_color()),
                )
                .child(
                    text("你的实例还在原来的服务器上。这个原生桌面端只负责连接、浏览和播放；不会修改服务端、CI 或部署。".to_owned())
                        .text_size(px(13.0))
                        .text_color(muted())
                        .line_height(nsh_core::LineHeight::Multiple(1.65))
                        .max_w(px(640.0)),
                )
                .child(
                    text(move || {
                        let state = session.get();
                        if state.expired {
                            "上次会话已过期，请重新登录。".to_owned()
                        } else if !state.base.is_empty() {
                            "已记住实例地址；登录后继续使用同一账号的本机记录。".to_owned()
                        } else {
                            "还没有保存实例地址。".to_owned()
                        }
                    })
                    .text_size(px(12.0))
                    .text_color(accent()),
                )
                .child(
                    view()
                        .flex_row()
                        .gap(px(9.0))
                        .child(button("连接实例".to_owned(), Btn::Primary, || state::go(Route::Connect)))
                        .children((!crate::visual_preview::official()).then(|| button("进入演示".to_owned(), Btn::Secondary, state::enter_demo))),
                ),
        )
        .child(
            view()
                .gap(px(10.0))
                .child(section_header(
                    "本机已有记录".to_owned(),
                    Some("记录属于上次登录的账号；登录后即可继续".to_owned()),
                    None,
                ))
                .child(poster_placeholder_row()),
        )
        .into_element()
}

fn poster_placeholder_row() -> AnyElement {
    let library = state::library();
    let entries = library.get();
    let works: Vec<Work> = entries
        .continue_watching()
        .iter()
        .take(5)
        .map(work_from_progress)
        .collect();
    if works.is_empty() {
        return empty_state(
            Icon::History,
            "还没有本机记录".to_owned(),
            "登录后播放任意一集，首页会从这里继续。".to_owned(),
            None,
        );
    }
    dynamic(move || {
        view()
            .grid()
            .grid_cols(5)
            .gap(px(14.0))
            .children(works.iter().map(|work| work_card(work, None)))
            .into_element()
    })
}

fn continue_section(entries: Vec<ProgressEntry>, has_history: bool) -> AnyElement {
    if entries.is_empty() {
        return view()
            .gap(px(12.0))
            .child(section_header(
                "继续观看".to_owned(),
                Some("播放一集后，这里会出现本机进度".to_owned()),
                None,
            ))
            .child(empty_state(
                Icon::Play,
                if has_history {
                    "没有未看完的内容".to_owned()
                } else {
                    "还没有观看记录".to_owned()
                },
                if has_history {
                    "本机历史里可以重播已完成的剧集；继续观看只保留未看完的进度。".to_owned()
                } else {
                    "从搜索选一部作品开始；暂停、切集和退出时都会写入本机进度。".to_owned()
                },
                Some(button(
                    "去搜索".to_owned(),
                    Btn::Primary,
                    state::open_search,
                )),
            ))
            .into_element();
    }
    let count = columns(360.0, 3);
    let cards: Vec<ProgressEntry> = entries.iter().take(6).cloned().collect();
    view()
        .gap(px(16.0))
        .child(section_header(
            "继续观看".to_owned(),
            Some("从上次停下的位置继续；源地址会重新解析".to_owned()),
            Some(button("全部历史", Btn::Ghost, || {
                state::go(Route::History)
            })),
        ))
        .child(dynamic(move || {
            view()
                .grid()
                .grid_cols(count.get())
                .gap(px(14.0))
                .children(cards.iter().map(continue_card))
                .into_element()
        }))
        .into_element()
}

fn continue_card(entry: &ProgressEntry) -> AnyElement {
    let work = work_from_progress(entry);
    let resume = entry.clone();
    let meta = format!(
        "{} · {}",
        entry.source_name,
        if entry.episode_title.is_empty() {
            "本机记录"
        } else {
            &entry.episode_title
        }
    );
    let preview = crate::visual_preview::styled();
    let thumbnail_width = if preview { 144.0 } else { 86.0 };
    view()
        .p(px(12.0))
        .rounded(px(RADIUS_CARD))
        .bg(if preview {
            preview_surface()
        } else {
            surface()
        })
        .border_1()
        .border_color(if preview { preview_surface() } else { border() })
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(format!("继续观看 {}", entry.title))
        .hover(move |s| s.bg(if preview { preview_hover() } else { hover() }))
        .active(|s| s.opacity(0.86))
        .on_press(move || state::resume_progress(&resume))
        .child(
            view()
                .w(px(thumbnail_width))
                .flex_shrink_0()
                .child(if preview {
                    preview_art(&work, true)
                } else {
                    poster_thumb(&work, 86.0)
                }),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(5.0))
                .child(
                    text(entry.title.clone())
                        .text_size(px(14.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text_color())
                        .number_of_lines(2),
                )
                .child(
                    text(meta)
                        .text_size(px(10.5))
                        .text_color(muted())
                        .number_of_lines(1)
                        .truncate(),
                )
                .children(
                    (entry.duration > 0.)
                        .then(|| progress_bar(entry.percent(), if preview { 3.0 } else { 4.0 })),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            text(if entry.duration > 0. {
                                format!(
                                    "上次看到 {} · {}",
                                    format_time(entry.position),
                                    percent_label(entry.percent())
                                )
                            } else {
                                format!("上次看到 {}", format_time(entry.position))
                            })
                            .text_size(px(10.0))
                            .text_color(faint())
                            .number_of_lines(1),
                        )
                        .child(
                            text("继续观看".to_owned())
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if preview { preview_accent() } else { accent() }),
                        ),
                ),
        )
        .into_element()
}

// ----------------------------- source browsing --------------------------

fn browse_work(item: &source_browse::Item) -> Work {
    Work {
        title: item.title.clone(),
        year: item.year.clone(),
        poster: item.poster.clone(),
        desc: item.desc.clone(),
        genres: item
            .type_name
            .split(['/', ',', '，', '、'])
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .take(2)
            .collect(),
        candidates: vec![Candidate {
            source: item.source.clone(),
            id: item.id.clone(),
            source_name: item.source_name.clone(),
            title: item.title.clone(),
            year: item.year.clone(),
            poster: item.poster.clone(),
            episodes: item.episodes.clone(),
            episode_titles: item.episode_titles.clone(),
            desc: item.desc.clone(),
            remarks: item.remarks.clone(),
            ..Candidate::default()
        }],
        weight: 0,
    }
}

fn browse_card(item: source_browse::Item, duanju: bool) -> AnyElement {
    let work = browse_work(&item);
    let meta = if item.year.is_empty() {
        item.source_name.clone()
    } else {
        format!("{} · {}", item.year, item.source_name)
    };
    let episodes = item.episodes.len();
    let open = item.clone();
    view()
        .gap(px(7.0))
        .rounded(px(RADIUS_CARD))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(format!("{}，{}", item.title, meta))
        .hover(|s| s.opacity(0.94))
        .active(|s| s.opacity(0.82))
        .on_press(move || {
            if duanju {
                state::open_duanju_item(&open);
            } else {
                state::open_source_item(&open);
            }
        })
        .child(poster(&work, true))
        .child(
            view()
                .px(px(2.0))
                .gap(px(3.0))
                .child(
                    text(item.title.clone())
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text_color())
                        .number_of_lines(1),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text(meta)
                                .text_size(px(11.0))
                                .text_color(muted())
                                .number_of_lines(1),
                        )
                        .children((episodes > 0).then(|| {
                            text(format!("{episodes} 集"))
                                .text_size(px(10.0))
                                .text_color(faint())
                        }))
                        .children(duanju.then(|| chip("竖屏", accent(), demo_tint()))),
                )
                .children((!item.remarks.is_empty()).then(|| {
                    text(item.remarks.clone())
                        .text_size(px(10.0))
                        .text_color(faint())
                        .number_of_lines(1)
                })),
        )
        .into_element()
}

fn browse_grid(items: Vec<source_browse::Item>, duanju: bool) -> AnyElement {
    let count = columns(180.0, 8);
    dynamic(move || {
        view()
            .grid()
            .grid_cols(count.get())
            .gap(px(14.0))
            .children(items.iter().cloned().map(|item| browse_card(item, duanju)))
            .into_element()
    })
}

fn site_chips(
    sites: Vec<(String, String)>,
    active: String,
    on_select: impl Fn(String) + Clone + 'static,
) -> AnyElement {
    view()
        .flex_row()
        .flex_wrap()
        .gap(px(6.0))
        .children(sites.into_iter().map(|(key, name)| {
            let selected = key == active;
            let action = on_select.clone();
            let target = key.clone();
            view()
                .h(px(30.0))
                .px(px(11.0))
                .rounded_full()
                .bg(if selected { demo_tint() } else { raised() })
                .border_1()
                .border_color(if selected {
                    accent_border(0.38)
                } else {
                    border()
                })
                .items_center()
                .justify_center()
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Button)
                .label(name.clone())
                .accessibility_state(AccessibilityState {
                    selected,
                    ..AccessibilityState::default()
                })
                .hover(|s| s.bg(hover()))
                .on_press(move || action(target.clone()))
                .child(
                    text(name)
                        .text_size(px(11.5))
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if selected { accent() } else { muted() })
                        .number_of_lines(1),
                )
                .into_element()
        }))
        .into_element()
}

fn category_chips(
    categories: Vec<source_browse::Category>,
    parent: String,
    category: String,
    on_parent: impl Fn(String) + Clone + 'static,
    on_category: impl Fn(String) + Clone + 'static,
) -> AnyElement {
    let hierarchical = source_browse::is_hierarchical(&categories);
    let parents = if hierarchical {
        source_browse::parents(&categories)
    } else {
        Vec::new()
    };
    let multi_parent = parents.len() > 1;
    let flat = if !hierarchical {
        categories.clone()
    } else if parents.len() == 1 {
        let mut list = parents.clone();
        list.extend(source_browse::children(&categories, &parents[0].id));
        list
    } else {
        Vec::new()
    };
    let children = if multi_parent {
        source_browse::children(&categories, &parent)
    } else {
        Vec::new()
    };
    let parent_name = categories
        .iter()
        .find(|item| item.id == parent)
        .map(|item| item.name.clone())
        .unwrap_or_default();
    let category_name = categories
        .iter()
        .find(|item| item.id == category)
        .map(|item| item.name.clone())
        .unwrap_or_default();
    let breadcrumb = if parent_name.is_empty() {
        category_name.clone()
    } else if category_name.is_empty() || category_name == parent_name {
        parent_name.clone()
    } else {
        format!("{parent_name} / {category_name}")
    };
    view()
        .gap(px(7.0))
        .children((!breadcrumb.is_empty()).then(|| {
            text(breadcrumb)
                .text_size(px(11.0))
                .text_color(faint())
                .number_of_lines(1)
        }))
        .children((!parents.is_empty()).then(|| {
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(5.0))
                .children(parents.into_iter().map(|item| {
                    let active = item.id == parent;
                    let action = on_parent.clone();
                    let target = item.id.clone();
                    category_chip(item.name, active, move || action(target.clone()))
                }))
        }))
        .children((!children.is_empty()).then(|| {
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(5.0))
                .children(children.into_iter().map(|item| {
                    let active = item.id == category;
                    let action = on_category.clone();
                    let target = item.id.clone();
                    category_chip(item.name, active, move || action(target.clone()))
                }))
        }))
        .children((!flat.is_empty()).then(|| {
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(5.0))
                .children(flat.into_iter().map(|item| {
                    let active = item.id == category;
                    let action = on_category.clone();
                    let target = item.id.clone();
                    category_chip(item.name, active, move || action(target.clone()))
                }))
        }))
        .into_element()
}

fn category_chip(label: String, active: bool, on_press: impl Fn() + 'static) -> AnyElement {
    view()
        .h(px(27.0))
        .px(px(9.0))
        .rounded_full()
        .bg(if active {
            raised()
        } else {
            alpha(0x000000, 0.0)
        })
        .border_1()
        .border_color(if active {
            accent_border(0.42)
        } else {
            border()
        })
        .items_center()
        .justify_center()
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(label.clone())
        .accessibility_state(AccessibilityState {
            selected: active,
            ..AccessibilityState::default()
        })
        .hover(|s| s.bg(hover()))
        .on_press(on_press)
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { text_color() } else { muted() })
                .number_of_lines(1),
        )
        .into_element()
}

fn pagination_footer(
    page: usize,
    page_count: usize,
    total: usize,
    loading: bool,
    on_more: impl Fn() + 'static,
    on_retry: impl Fn() + 'static,
) -> AnyElement {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            text(format!(
                "第 {} / {} 页 · {} 条{}",
                page.max(1),
                page_count.max(page),
                total,
                if page < page_count {
                    ""
                } else {
                    " · 已到末页"
                }
            ))
            .text_size(px(10.5))
            .text_color(faint()),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .children(loading.then(|| {
                    text("正在加载下一页…")
                        .text_size(px(11.0))
                        .text_color(muted())
                }))
                .children(
                    (page < page_count && !loading)
                        .then(|| button("加载更多", Btn::Secondary, on_more)),
                )
                .child(button("刷新列表", Btn::Ghost, on_retry)),
        )
        .into_element()
}

pub fn source_browse_page() -> AnyElement {
    let browse = state::source_browse_state();
    let special = computed(move || browse.get().special);
    let session = state::session();
    let demo_mode = session.get().demo();
    let connected = session.get().connected();
    let input = signal(state::source_browse_state().get().search_input);
    page_scroll(
        view()
            .gap(px(14.0))
            .child(page_head(
                "单源浏览",
                "按片源分类浏览；切源会清空旧分类与分页，源内搜索只查当前源".to_string(),
                vec![
                    button("刷新源列表", Btn::Ghost, state::source_refresh_sites),
                    demo_badge_if(demo_mode),
                ],
            ))
            .children((!connected && !demo_mode).then(|| {
                empty_state(
                    Icon::Server,
                    "需要连接实例",
                    "单源浏览使用实例已授权的片源；演示模式没有额外片源。",
                    Some(button("去连接", Btn::Primary, || {
                        state::go(Route::Connect)
                    })),
                )
            }))
            .children((connected && !demo_mode).then(move || {
                view()
                    .gap(px(12.0))
                    .child(dynamic(move || {
                        if special.get() {
                            special_search()
                        } else {
                            view().into_element()
                        }
                    }))
                    .child(dynamic(move || source_browse_panel(&browse)))
                    .child(source_search_row(input))
                    .child(dynamic(move || source_search_status(&browse, input)))
                    .child(dynamic(move || source_list_body(&browse)))
                    .into_element()
            }))
            .children(demo_mode.then(|| {
                empty_state(
                    Icon::Server,
                    "演示模式没有单源浏览",
                    "演示片单是受控的虚构作品；单源分类需要实例的已授权采集源。",
                    Some(button("回到搜索", Btn::Primary, state::open_search)),
                )
            }))
            .into_element(),
    )
}

fn special_search() -> AnyElement {
    let draft = signal(String::new());
    let serial = signal(0u64);
    let status = signal(String::new());
    let results = signal(Vec::<Work>::new());
    let owner = Owner::current();
    let run = move || {
        let q = draft.get_untracked().trim().to_owned();
        let id = serial.get_untracked() + 1;
        serial.set(id);
        results.set(Vec::new());
        if q.is_empty() {
            status.set(String::new());
            return;
        }
        let session = state::session().get_untracked();
        status.set("正在查询已获授权的特殊片源…".into());
        owner.run(|| {
            spawn(async move {
                let result =
                    crate::api::search_scoped(&session.base, &session.token, &q, true).await;
                if serial.get_untracked() != id
                    || state::session().get_untracked().generation != session.generation
                    || !state::source_browse_state().get_untracked().special
                {
                    return;
                }
                match result {
                    Ok(rows) => {
                        let works = crate::model::rank_works(crate::model::group_results(rows), &q);
                        status.set(format!("{} 部匹配作品", works.len()));
                        results.set(works);
                    }
                    Err(err) => status.set(err.message()),
                }
            })
        });
    };
    view()
        .gap(px(8.0))
        .child(dynamic(|| {
            let lib = state::library()
                .get()
                .visible_for_base(&state::session().get().base)
                .for_source_scope(true);
            view()
                .gap(px(6.))
                .children((!lib.favorites.is_empty()).then(|| {
                    works_grid(
                        lib.favorites.iter().map(work_from_favorite).collect(),
                        210.,
                        7,
                        false,
                    )
                }))
                .children(
                    (!lib.continue_watching().is_empty())
                        .then(|| continue_section(lib.continue_watching(), false)),
                )
                .into_element()
        }))
        .child(field(
            "特殊源专区",
            draft,
            "输入片名，仅查询特殊片源",
            false,
            |_| {},
            run,
        ))
        .child(button("查询特殊片源", Btn::Primary, run))
        .child(text(move || status.get()).text_color(muted()))
        .child(dynamic(move || works_grid(results.get(), 210., 7, false)))
        .into_element()
}

fn source_browse_panel(browse: &Signal<SourceBrowseState>) -> AnyElement {
    let state_now = browse.get();
    view()
        .p(px(12.0))
        .rounded(px(RADIUS_CARD))
        .bg(surface())
        .border_1()
        .border_color(border())
        .gap(px(9.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    text("片源")
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(faint()),
                )
                .children((state_now.sites_phase == LoadPhase::Loading).then(|| {
                    text("正在读取可用片源…")
                        .text_size(px(11.0))
                        .text_color(muted())
                }))
                .children((!state_now.sites_error.is_empty()).then(|| {
                    text(state_now.sites_error.clone())
                        .text_size(px(11.0))
                        .text_color(danger())
                }))
                .children((!state_now.sites.is_empty()).then(|| {
                    text(format!("{} 个可用源", state_now.sites.len()))
                        .text_size(px(10.5))
                        .text_color(faint())
                })),
        )
        .children((!state_now.sites.is_empty()).then(|| {
            site_chips(
                state_now
                    .sites
                    .iter()
                    .map(|site| (site.key.clone(), site.name.clone()))
                    .collect(),
                state_now.source.clone(),
                state::source_select,
            )
        }))
        .children((!state_now.categories.is_empty()).then(|| {
            category_chips(
                state_now.categories.clone(),
                state_now.parent.clone(),
                state_now.category.clone(),
                state::source_set_parent,
                state::source_set_category,
            )
        }))
        .children((state_now.sites_phase == LoadPhase::Error).then(|| {
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(button("重试", Btn::Secondary, state::source_retry))
                .child(button(
                    "刷新源列表",
                    Btn::Ghost,
                    state::source_refresh_sites,
                ))
        }))
        .into_element()
}

fn source_search_row(draft: Signal<String>) -> AnyElement {
    let submit = {
        move || {
            state::source_search_input(draft.get());
            state::source_run_search();
        }
    };
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(7.0))
        .child(
            input()
                .value(move || draft.get())
                .placeholder("在这个源内搜索片名…")
                .placeholder_color(|| color(faint()))
                .text_color(text_color())
                .text_size(px(12.0))
                .h(px(34.0))
                .flex_1()
                .min_w(px(200.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .bg(raised())
                .border_1()
                .border_color(border())
                .focus(|s| s.border_color(accent_border(0.55)))
                .on_change(move |value: &str| draft.set(value.to_owned()))
                .on_submit(move |_: &str| submit()),
        )
        .child(button("源内搜索", Btn::Secondary, submit))
        .into_element()
}

fn source_search_status(browse: &Signal<SourceBrowseState>, input: Signal<String>) -> AnyElement {
    let state_now = browse.get();
    if !state_now.searching {
        return view().into_element();
    }
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            text(format!("只搜索当前源：{}", state_now.keyword))
                .text_size(px(11.0))
                .text_color(muted()),
        )
        .child(chip("源内搜索", accent(), demo_tint()))
        .child(button("返回浏览", Btn::Ghost, move || {
            input.set(String::new());
            state::source_back_browse();
        }))
        .into_element()
}

fn source_list_body(browse: &Signal<SourceBrowseState>) -> AnyElement {
    let state_now = browse.get();
    if state_now.sites_phase == LoadPhase::Ready && state_now.sites.is_empty() {
        return empty_state(
            Icon::Server,
            "当前账号没有可用片源",
            "管理员没有为这个账号启用采集源，或源全部被禁用；刷新源列表后重试。",
            Some(button(
                "刷新源列表",
                Btn::Secondary,
                state::source_refresh_sites,
            )),
        );
    }
    if state_now.phase == LoadPhase::Error {
        return view()
            .gap(px(10.0))
            .child(empty_state(
                Icon::Alert,
                "片源浏览没有完成",
                state_now.error.clone(),
                Some(button("重试", Btn::Primary, state::source_retry)),
            ))
            .into_element();
    }
    if (state_now.phase == LoadPhase::Idle || state_now.phase == LoadPhase::Loading)
        && state_now.items.is_empty()
    {
        return view()
            .grid()
            .grid_cols(5)
            .gap(px(14.0))
            .children((0..10).map(|_| skeleton_card()))
            .into_element();
    }
    if state_now.categories.is_empty() {
        return empty_state(
            Icon::Server,
            "这个源没有可用分类",
            if state_now.notice.is_empty() {
                "源站没有返回分类列表；它可能暂时不可用，换一个源或稍后重试。".to_string()
            } else {
                state_now.notice.clone()
            },
            Some(button("重试", Btn::Secondary, state::source_retry)),
        );
    }
    if state_now.items.is_empty() {
        return empty_state(
            Icon::Search,
            if state_now.searching {
                "这个源内没有找到匹配内容"
            } else {
                "这个分类没有条目"
            },
            if state_now.notice.is_empty() {
                "这个源可能暂时不可用；换一个分类或源后重试。".to_string()
            } else {
                state_now.notice.clone()
            },
            Some(button("重试", Btn::Secondary, state::source_retry)),
        );
    }
    view()
        .gap(px(12.0))
        .children(
            (!state_now.notice.is_empty()).then(|| notice_banner_text(&state_now.notice, false)),
        )
        .child(browse_grid(state_now.items.clone(), false))
        .child(pagination_footer(
            state_now.page,
            state_now.page_count,
            state_now.total,
            state_now.loading_more,
            state::source_more,
            || {
                state::source_retry();
            },
        ))
        .into_element()
}

// ------------------------------ short drama -----------------------------

pub fn duanju_page() -> AnyElement {
    let duanju = state::duanju_state();
    let session = state::session();
    let connected = session.get().connected();
    let demo_mode = session.get().demo();
    page_scroll(
        view()
            .gap(px(14.0))
            .child(page_head(
                "短剧",
                "实例已授权的短剧采集源；分类来自源站，竖屏连播从详情进入".to_string(),
                vec![
                    button("刷新源列表", Btn::Ghost, state::duanju_refresh_sites),
                    demo_badge_if(demo_mode),
                ],
            ))
            .children((!connected && !demo_mode).then(|| {
                empty_state(
                    Icon::Play,
                    "需要连接实例",
                    "短剧列表来自实例配置的采集源；演示模式没有短剧片源。",
                    Some(button("去连接", Btn::Primary, || {
                        state::go(Route::Connect)
                    })),
                )
            }))
            .children((connected && !demo_mode).then(move || {
                view()
                    .gap(px(12.0))
                    .child(dynamic(move || duanju_body(&duanju)))
                    .into_element()
            }))
            .children(demo_mode.then(|| {
                empty_state(
                    Icon::Film,
                    "演示模式没有短剧片源",
                    "短剧列表与竖屏连播需要实例里已配置的短剧采集源。",
                    Some(button("回到搜索", Btn::Primary, state::open_search)),
                )
            }))
            .into_element(),
    )
}

fn duanju_body(duanju: &Signal<DuanjuState>) -> AnyElement {
    let state_now = duanju.get();
    view()
        .gap(px(12.0))
        .child(
            view()
                .p(px(12.0))
                .rounded(px(RADIUS_CARD))
                .bg(surface())
                .border_1()
                .border_color(border())
                .gap(px(9.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            text("短剧源")
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(faint()),
                        )
                        .children((state_now.sites_phase == LoadPhase::Loading).then(|| {
                            text("正在筛选包含短剧分类的源…")
                                .text_size(px(11.0))
                                .text_color(muted())
                        }))
                        .children((!state_now.sites_error.is_empty()).then(|| {
                            text(state_now.sites_error.clone())
                                .text_size(px(11.0))
                                .text_color(danger())
                        })),
                )
                .children((!state_now.sites.is_empty()).then(|| {
                    site_chips(
                        state_now
                            .sites
                            .iter()
                            .map(|site| (site.key.clone(), site.name.clone()))
                            .collect(),
                        state_now.source.clone(),
                        state::duanju_select,
                    )
                }))
                .children((!state_now.categories.is_empty()).then(|| {
                    category_chips(
                        state_now.categories.clone(),
                        state_now.parent.clone(),
                        state_now.category.clone(),
                        state::duanju_set_parent,
                        state::duanju_set_category,
                    )
                }))
                .children(state_now.sites.is_empty().then(|| {
                    text("当前配置没有包含短剧分类的采集源；添加短剧源后刷新。")
                        .text_size(px(11.0))
                        .text_color(muted())
                })),
        )
        .child(duanju_recommend_section(&state_now))
        .child(duanju_list_body(duanju))
        .into_element()
}

fn duanju_recommend_section(state_now: &DuanjuState) -> AnyElement {
    if state_now.recommends_phase == LoadPhase::Loading {
        return view()
            .gap(px(8.0))
            .child(section_header(
                "热播短剧",
                Some("正在读取推荐…".to_string()),
                None,
            ))
            .child(
                view()
                    .h(px(120.0))
                    .w_full()
                    .rounded(px(RADIUS_CARD))
                    .bg(raised()),
            )
            .into_element();
    }
    if state_now.recommends_phase == LoadPhase::Error {
        return view()
            .p(px(11.0))
            .rounded(px(9.0))
            .bg(danger_tint())
            .border_1()
            .border_color(danger_border(0.3))
            .flex_row()
            .items_center()
            .gap_3()
            .child(
                text(format!(
                    "热播短剧没有加载成功：{}",
                    state_now.recommends_error
                ))
                .flex_1()
                .text_size(px(11.0))
                .text_color(danger())
                .number_of_lines(2),
            )
            .child(button("重试", Btn::Ghost, state::duanju_retry_recommends))
            .into_element();
    }
    if state_now.recommends.is_empty() {
        return view().into_element();
    }
    view()
        .gap(px(10.0))
        .child(section_header(
            "热播短剧",
            Some("来自第一个可用短剧源；失败不会伪装成空推荐".to_string()),
            None,
        ))
        .child(browse_grid(
            state_now.recommends.iter().take(6).cloned().collect(),
            true,
        ))
        .into_element()
}

fn duanju_list_body(duanju: &Signal<DuanjuState>) -> AnyElement {
    let state_now = duanju.get();
    if state_now.sites_phase == LoadPhase::Ready && state_now.sites.is_empty() {
        return empty_state(
            Icon::Film,
            "当前没有短剧采集源",
            "实例里没有声明短剧分类的源；添加短剧源后刷新源列表。",
            Some(button(
                "刷新源列表",
                Btn::Secondary,
                state::duanju_refresh_sites,
            )),
        );
    }
    if state_now.phase == LoadPhase::Error {
        return view()
            .gap(px(10.0))
            .child(empty_state(
                Icon::Alert,
                "短剧列表没有完成",
                state_now.error.clone(),
                Some(button("重试", Btn::Primary, state::duanju_retry)),
            ))
            .into_element();
    }
    if (state_now.phase == LoadPhase::Idle || state_now.phase == LoadPhase::Loading)
        && state_now.items.is_empty()
    {
        return view()
            .grid()
            .grid_cols(5)
            .gap(px(14.0))
            .children((0..10).map(|_| skeleton_card()))
            .into_element();
    }
    if state_now.items.is_empty() {
        return empty_state(
            Icon::Film,
            "这个分类还没有短剧",
            if state_now.notice.is_empty() {
                "换一个分类或源；短剧源可能暂时不可用。".to_string()
            } else {
                state_now.notice.clone()
            },
            Some(button("重试", Btn::Secondary, state::duanju_retry)),
        );
    }
    view()
        .gap(px(12.0))
        .children(
            (!state_now.notice.is_empty()).then(|| notice_banner_text(&state_now.notice, false)),
        )
        .child(browse_grid(state_now.items.clone(), true))
        .child(pagination_footer(
            state_now.page,
            state_now.page_count,
            state_now.total,
            state_now.loading_more,
            state::duanju_more,
            || {
                state::duanju_retry();
            },
        ))
        .into_element()
}

// -------------------------------- search --------------------------------

pub fn search_page() -> AnyElement {
    let search = state::search_state();
    let session = state::session();
    let demo_mode = session.get().demo();
    on_key_with(
        "down",
        nsh_core::element::KeyOptions {
            when: nsh_core::keymap::When::Always,
            for_focus: true,
            ..Default::default()
        },
        move |_| state::move_suggestion(1),
    );
    on_key_with(
        "up",
        nsh_core::element::KeyOptions {
            when: nsh_core::keymap::When::Always,
            for_focus: true,
            ..Default::default()
        },
        move |_| state::move_suggestion(-1),
    );
    let suggestions = dynamic(move || {
        let state_ = search.get();
        if state_.draft.trim().is_empty() || state_.suggestions.is_empty() {
            return view().into_element();
        }
        suggestion_card()
    });
    let content = dynamic(move || {
        let state_ = search.get();
        if state_.draft.trim().is_empty() && state_.phase != LoadPhase::Loading {
            return search_idle(demo_mode);
        }
        match state_.phase {
            LoadPhase::Idle => search_idle(demo_mode),
            LoadPhase::Loading => search_loading(&state_),
            LoadPhase::Error if state_.discovery_item.is_some() => view().into_element(),
            LoadPhase::Error
                if crate::visual_preview::official() && state::session().get().guest() =>
            {
                empty_state(
                    Icon::Alert,
                    "公开目录暂不可用",
                    "登录后可搜索账号有权访问的片源，并自动继续这次搜索。",
                    Some(button(
                        "登录并继续搜索",
                        Btn::Primary,
                        state::open_guest_login,
                    )),
                )
            }
            LoadPhase::Error => view()
                .gap(px(14.0))
                .child(empty_state(
                    Icon::Alert,
                    "搜索没有完成",
                    if state_.error.is_empty() {
                        "请检查连接后重试。".to_string()
                    } else {
                        state_.error.clone()
                    },
                    Some(button("重试", Btn::Primary, state::run_search)),
                ))
                .into_element(),
            LoadPhase::Ready => {
                if state_.works.is_empty() {
                    if crate::visual_preview::official() && state::session().get().guest() {
                        return empty_state(
                            Icon::Search,
                            "公开目录中没有匹配的作品",
                            "登录后搜索账号有权访问的片源，并自动继续这次搜索。",
                            Some(button(
                                "登录并继续搜索",
                                Btn::Primary,
                                state::open_guest_login,
                            )),
                        );
                    }
                    view()
                        .gap(px(14.0))
                        .child(empty_state(
                            Icon::Search,
                            "没有找到匹配的内容",
                            "换一个片名、类型或片源名称。聚合只在标题与年份完全一致时合并卡片，不会把同名作品强行并成一条。",
                            Some(button("再试一次", Btn::Secondary, state::open_search)),
                        ))
                        .into_element()
                } else {
                    search_results(&state_, demo_mode)
                }
            }
        }
    });
    page_scroll(
        view()
            .gap(px(16.0))
            .child(page_head(
                "搜索",
                if demo_mode {
                    "演示片单在本机即时筛选；真实实例会聚合所有已启用片源".to_string()
                } else {
                    "首个片源到达即显示；断流时自动降级到普通搜索".to_string()
                },
                vec![
                    button("返回".to_owned(), Btn::Ghost, state::back).into_element(),
                    when(
                        move || search.get().phase == LoadPhase::Loading,
                        || button("取消", Btn::Ghost, state::cancel_search),
                    )
                    .into_element(),
                    demo_badge_if(demo_mode),
                ],
            ))
            .child(dynamic(move || {
                let s = search.get();
                let Some(item) = s.discovery_item else {
                    return view().into_element();
                };
                let feedback = match s.phase {
                    LoadPhase::Loading => {
                        format!("正在查找片源 · 已响应 {} 个来源", s.completed_sources)
                    }
                    LoadPhase::Ready => format!("匹配到 {} 部作品 · 请选择确认", s.works.len()),
                    LoadPhase::Error => format!("查源失败 · {}", s.error),
                    LoadPhase::Idle => "查源已停止".to_owned(),
                };
                let work = Work {
                    title: item.title.clone(),
                    year: item.year.clone(),
                    poster: item.poster.clone(),
                    ..Default::default()
                };
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(view().w(px(62.0)).child(poster(&work, true)))
                    .child(
                        view()
                            .flex_1()
                            .child(h2(item.title.clone()))
                            .child(note(feedback)),
                    )
                    .children(
                        (s.phase == LoadPhase::Error
                            || (s.phase == LoadPhase::Ready && s.works.is_empty()))
                        .then(|| {
                            button("重新查源", Btn::Secondary, move || {
                                state::discover_open_item(&item)
                            })
                        }),
                    )
                    .into_element()
            }))
            .child(suggestions)
            .children((!demo_mode).then(acg_resources::section))
            .child(content)
            .into_element(),
    )
}

fn demo_badge_if(demo_mode: bool) -> AnyElement {
    if demo_mode {
        demo_chip()
    } else {
        view().into_element()
    }
}

fn search_results(state_: &SearchState, demo_mode: bool) -> AnyElement {
    let sources: usize = state_.works.iter().map(|work| work.candidates.len()).sum();
    view()
        .gap(px(14.0))
        .children(progress_strip(state_))
        .children((!state_.notice.is_empty()).then(|| notice_banner(state_)))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(9.0))
                .child(
                    text(format!("{} 部作品", state_.works.len()))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text_color()),
                )
                .child(
                    text(format!("{sources} 个片源结果"))
                        .text_size(px(11.5))
                        .text_color(muted()),
                )
                .children(
                    (!state_.query.is_empty())
                        .then(|| chip(format!("“{}”", state_.query), accent(), demo_tint())),
                )
                .children(demo_mode.then(demo_chip)),
        )
        .child(filtered_search_grid(
            state_.works.clone(),
            state_.query.clone(),
        ))
        .into_element()
}

fn filtered_search_grid(works: Vec<Work>, query: String) -> AnyElement {
    let expanded = signal(false);
    let title = signal(String::new());
    let source = signal(String::new());
    let year = signal(String::new());
    let prefs = state::settings().get_untracked();
    let exact = signal(prefs.exact_search);
    let fold = signal(prefs.simplify_search);
    let order = signal(0_u8);
    view()
        .gap(px(10.0))
        .child(dynamic(move || {
            button(
                if expanded.get() {
                    "收起筛选"
                } else {
                    "筛选结果"
                },
                Btn::Secondary,
                move || expanded.set(!expanded.get()),
            )
        }))
        .child(dynamic(move || {
            if !expanded.get() {
                return view().into_element();
            }
            view()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(field("标题", title, "片名关键词", false, |_| {}, || {}))
                        .child(field(
                            "片源",
                            source,
                            "片源名称或标识",
                            false,
                            |_| {},
                            || {},
                        ))
                        .child(field("年份", year, "例如 2024", false, |_| {}, || {})),
                )
                .child(dynamic(move || {
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(button(
                            "精确匹配",
                            if exact.get() {
                                Btn::Primary
                            } else {
                                Btn::Secondary
                            },
                            move || {
                                let next = !exact.get();
                                exact.set(next);
                                state::update_settings(|s| s.exact_search = next);
                            },
                        ))
                        .child(button(
                            "繁简通搜",
                            if fold.get() {
                                Btn::Primary
                            } else {
                                Btn::Secondary
                            },
                            move || {
                                let next = !fold.get();
                                fold.set(next);
                                state::update_settings(|s| s.simplify_search = next);
                            },
                        ))
                        .child(button(
                            ["相关度排序", "年份从新到旧", "年份从旧到新"][order.get() as usize],
                            Btn::Secondary,
                            move || order.set((order.get() + 1) % 3),
                        ))
                        .child(button("重置筛选", Btn::Ghost, move || {
                            title.set(String::new());
                            source.set(String::new());
                            year.set(String::new());
                            exact.set(false);
                            fold.set(true);
                            state::update_settings(|s| {
                                s.exact_search = false;
                                s.simplify_search = true;
                            });
                            order.set(0);
                        }))
                        .into_element()
                }))
                .into_element()
        }))
        .child(dynamic(move || {
            let filter = crate::result_filter::ResultFilter {
                title: title.get(),
                source: source.get(),
                year: year.get(),
                exact: exact.get(),
                fold: fold.get(),
                order: order.get(),
            };
            let matches = filter.apply(&works, &query);
            if matches.is_empty() {
                return text("没有符合当前筛选的作品")
                    .text_color(muted())
                    .into_element();
            }
            view()
                .gap(px(8.0))
                .children(
                    (matches.len() != works.len()).then(|| {
                        text(format!("筛选后 {} 部作品", matches.len())).text_color(muted())
                    }),
                )
                .child(works_grid(matches, 210.0, 7, true))
                .into_element()
        }))
        .into_element()
}

fn search_loading(state_: &SearchState) -> AnyElement {
    if state_.works.is_empty() {
        return view()
            .gap(px(12.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(9.0))
                    .child(
                        text("正在聚合片源…")
                            .text_size(px(13.0))
                            .text_color(muted()),
                    )
                    .child(button("取消", Btn::Ghost, state::cancel_search)),
            )
            .children(progress_strip(state_))
            .children((!state_.notice.is_empty()).then(|| notice_banner(state_)))
            .child(
                view()
                    .grid()
                    .grid_cols(5)
                    .gap(px(16.0))
                    .children((0..10).map(|_| skeleton_card())),
            )
            .into_element();
    }
    view()
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(9.0))
                .child(
                    text("正在等待其余片源…")
                        .text_size(px(13.0))
                        .text_color(muted()),
                )
                .child(button("取消", Btn::Ghost, state::cancel_search)),
        )
        .children(progress_strip(state_))
        .children((!state_.notice.is_empty()).then(|| notice_banner(state_)))
        .child(works_grid(state_.works.clone(), 210.0, 7, true))
        .into_element()
}

/// Per-source arrival: how many of the instance's sources have answered and
/// which ones failed. Results already on screen stay above it.
fn progress_strip(state_: &SearchState) -> Option<AnyElement> {
    if state_.total_sources == 0 && state_.sources.is_empty() {
        return None;
    }
    let total = state_.total_sources.max(state_.completed_sources);
    let label = if total == 0 {
        format!("已完成 {} 个片源", state_.completed_sources)
    } else {
        format!(
            "已完成 {} / {} 个片源",
            state_.completed_sources.min(total),
            total
        )
    };
    Some(
        view()
            .p(px(11.0))
            .rounded(px(9.0))
            .bg(surface())
            .border_1()
            .border_color(border())
            .gap(px(8.0))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        text(label)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(text_color()),
                    )
                    .child(
                        text(format!("已到 {} 条", state_.results.len()))
                            .text_size(px(11.0))
                            .text_color(muted()),
                    )
                    .children(
                        (state_.phase == LoadPhase::Loading)
                            .then(|| text("流式接收中").text_size(px(10.5)).text_color(accent())),
                    ),
            )
            .children((!state_.sources.is_empty()).then(|| {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(state_.sources.iter().map(|source| {
                        let (fg, bg) = if source.error.is_some() {
                            (danger(), danger_tint())
                        } else if source.count == 0 {
                            (muted(), raised())
                        } else {
                            (success(), success_tint())
                        };
                        let label = if let Some(error) = &source.error {
                            format!("{} · {}", source.name, error)
                        } else if source.count == 0 {
                            format!("{} · 0", source.name)
                        } else {
                            format!("{} · {}", source.name, source.count)
                        };
                        chip(label, fg, bg)
                    }))
            }))
            .into_element(),
    )
}

fn notice_banner(state_: &SearchState) -> AnyElement {
    let (fg, bg, border) = if state_.partial {
        (
            crate::ui::theme::danger(),
            danger_tint(),
            danger_border(0.3),
        )
    } else {
        (accent(), demo_tint(), accent_border(0.3))
    };
    view()
        .p(px(11.0))
        .rounded(px(9.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex_row()
        .items_center()
        .gap_3()
        .child(
            text(state_.notice.clone())
                .flex_1()
                .text_size(px(11.5))
                .text_color(fg)
                .line_height(nsh_core::LineHeight::Multiple(1.5))
                .number_of_lines(3),
        )
        .child(button("重试", Btn::Ghost, state::run_search))
        .into_element()
}

fn search_idle(demo_mode: bool) -> AnyElement {
    let search = state::search_state();
    let works = if demo_mode { demo::works() } else { Vec::new() };
    view()
        .gap(px(16.0))
        .children(
            (!search.get().history.is_empty() && search.get().draft.trim().is_empty())
                .then(history_card),
        )
        .child(
            view()
                .p(px(20.0))
                .rounded(px(RADIUS_CARD))
                .bg(surface())
                .border_1()
                .border_color(border())
                .gap(px(12.0))
                .child(
                    text(if demo_mode {
                        "试试搜“演示”".to_string()
                    } else {
                        "从片名开始".to_string()
                    })
                    .text_size(px(17.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(text_color()),
                )
                .child(
                    text(if demo_mode {
                        "演示片单包含五部虚构作品，覆盖 MP4、HLS、AES-128 与范围请求。搜索建议与历史在演示中只保存在本机。".to_string()
                    } else {
                        "输入片名后按 Enter。首个片源到达就显示；每源进度、失败与超时会单独标注，断流时补一次普通搜索。".to_string()
                    })
                    .text_size(px(12.0))
                    .text_color(muted())
                    .line_height(nsh_core::LineHeight::Multiple(1.6)),
                )
                .children(demo_mode.then(|| {
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .children(
                            ["回声", "暮色", "远山", "蓝色", "短测试"]
                                .into_iter()
                                .map(|value| search_chip(value.to_string(), true)),
                        )
                }))
                .children((!demo_mode).then(|| {
                    text("搜索历史会自动同步到实例；删除单条或清空会同时更新本机与实例。")
                        .text_size(px(10.5))
                        .text_color(faint())
                })),
        )
        .children((!works.is_empty()).then(|| {
            view()
                .gap(px(12.0))
                .child(section_header(
                    "演示片单",
                    Some("点击卡片查看片源与剧集".to_string()),
                    Some(demo_chip()),
                ))
                .child(works_grid(works, 210.0, 7, true))
        }))
        .into_element()
}

fn suggestion_card() -> AnyElement {
    let search = state::search_state();
    view()
        .p(px(14.0))
        .rounded(px(RADIUS_CARD))
        .bg(surface())
        .border_1()
        .border_color(border())
        .gap(px(9.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("联想词")
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(faint())
                        .letter_spacing(px(0.8)),
                )
                .child(
                    text("来自首个可用片源")
                        .text_size(px(10.0))
                        .text_color(faint()),
                ),
        )
        .child(
            view().flex_row().flex_wrap().gap(px(8.0)).children(
                search
                    .get()
                    .suggestions
                    .iter()
                    .enumerate()
                    .map(|(index, value)| {
                        suggestion_chip(value.clone(), search.get().suggestion_index == Some(index))
                    }),
            ),
        )
        .into_element()
}

fn suggestion_chip(label: String, active: bool) -> AnyElement {
    let action = label.clone();
    view()
        .h(px(30.0))
        .px(px(12.0))
        .rounded_full()
        .bg(if active { demo_tint() } else { raised() })
        .border_1()
        .border_color(if active {
            accent_border(0.55)
        } else {
            border()
        })
        .items_center()
        .justify_center()
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(format!("搜索：{label}"))
        .hover(|s| s.bg(hover()))
        .on_press(move || state::search_for(action.clone()))
        .child(
            text(label)
                .text_size(px(11.5))
                .text_color(if active { accent() } else { muted() })
                .number_of_lines(1),
        )
        .into_element()
}

fn history_card() -> AnyElement {
    let search = state::search_state();
    let confirm = signal(false);
    let clear = move || {
        if confirm.get() {
            state::clear_search_history();
            confirm.set(false);
        } else {
            confirm.set(true);
            state::toast(
                "再次点击“清空”会删除全部搜索历史；实例端也会同步清空。",
                ToastTone::Info,
            );
        }
    };
    view()
        .p(px(14.0))
        .rounded(px(RADIUS_CARD))
        .bg(surface())
        .border_1()
        .border_color(border())
        .gap(px(9.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("搜索历史")
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(faint())
                        .letter_spacing(px(0.8)),
                )
                .child(button("清空", Btn::Ghost, clear)),
        )
        .child(
            view().flex_row().flex_wrap().gap(px(8.0)).children(
                search
                    .get()
                    .history
                    .iter()
                    .map(|keyword| history_chip(keyword.clone())),
            ),
        )
        .into_element()
}

fn search_chip(label: String, emphasis: bool) -> AnyElement {
    let action = label.clone();
    view()
        .h(px(30.0))
        .px(px(12.0))
        .rounded_full()
        .bg(if emphasis { demo_tint() } else { raised() })
        .border_1()
        .border_color(if emphasis {
            accent_border(0.3)
        } else {
            border()
        })
        .items_center()
        .justify_center()
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(format!("搜索：{label}"))
        .hover(|s| s.bg(hover()))
        .on_press(move || state::search_for(action.clone()))
        .child(
            text(label)
                .text_size(px(11.5))
                .text_color(if emphasis { accent() } else { muted() })
                .number_of_lines(1),
        )
        .into_element()
}

fn history_chip(keyword: String) -> AnyElement {
    let search_for = keyword.clone();
    let remove = keyword.clone();
    view()
        .h(px(30.0))
        .pl(px(11.0))
        .pr(px(4.0))
        .rounded_full()
        .bg(raised())
        .border_1()
        .border_color(border())
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .child(
            view()
                .h_full()
                .items_center()
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Button)
                .label(format!("搜索：{keyword}"))
                .on_press(move || state::search_for(search_for.clone()))
                .child(
                    text(keyword)
                        .text_size(px(11.5))
                        .text_color(muted())
                        .number_of_lines(1),
                ),
        )
        .child(
            view()
                .size(px(21.0))
                .rounded_full()
                .items_center()
                .justify_center()
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Button)
                .label(format!("删除搜索历史：{remove}"))
                .hover(|s| s.bg(hover()))
                .on_press(move || state::remove_search_history(&remove))
                .child(icon(Icon::Close, 10.0, faint)),
        )
        .into_element()
}

fn skeleton_card() -> AnyElement {
    view()
        .gap(px(8.0))
        .child(
            view()
                .w_full()
                .aspect_ratio(2.0 / 3.0)
                .rounded(px(RADIUS_CARD))
                .bg(raised())
                .border_1()
                .border_color(line()),
        )
        .child(
            view()
                .w(px(120.0))
                .h(px(10.0))
                .rounded(px(5.0))
                .bg(raised()),
        )
        .child(view().w(px(80.0)).h(px(8.0)).rounded(px(4.0)).bg(line()))
        .into_element()
}

// -------------------------------- discover ------------------------------

pub fn discover_page() -> AnyElement {
    let session = state::session();
    let demo_mode = session.get().demo();
    if crate::visual_preview::modern_shell() {
        let expanded = signal(false);
        return page_scroll(
            view()
                .gap(px(18.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    text("筛选")
                                        .text_size(px(20.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(text_color()),
                                )
                                .child(demo_badge_if(demo_mode)),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(dynamic(|| {
                                    if !state::discover_state().get().filters.is_default() {
                                        button(
                                            "重置筛选",
                                            Btn::Ghost,
                                            state::discover_reset_filters,
                                        )
                                    } else {
                                        view().into_element()
                                    }
                                }))
                                .children((!demo_mode).then(|| {
                                    button("专题推荐", Btn::Secondary, || {
                                        state::go(Route::Editorial)
                                    })
                                }))
                                .child(button("刷新", Btn::Ghost, state::discover_retry))
                                .child(
                                    view()
                                        .size(px(32.0))
                                        .rounded(px(6.0))
                                        .items_center()
                                        .justify_center()
                                        .focusable(true)
                                        .focus_visible(keyboard_focus)
                                        .role(AccessibilityRole::Button)
                                        .label("关闭片库筛选".to_owned())
                                        .hover(|s| s.bg(hover()))
                                        .on_press(|| {
                                            if !state::nav().get().stack.is_empty() {
                                                state::back();
                                            } else {
                                                state::go(Route::Home);
                                            }
                                        })
                                        .child(icon(Icon::Close, 16.0, muted)),
                                ),
                        ),
                )
                .child(dynamic(move || trial_filter_matrix(expanded)))
                .child(dynamic(move || discover_body(demo_mode)))
                .into_element(),
        );
    }
    page_scroll(
        view()
            .gap(px(16.0))
            .child(page_head(
                "发现",
                if demo_mode {
                    "演示样片：本机示例数据，不请求豆瓣或 Bangumi".to_string()
                } else {
                    "豆瓣热门/最新/高分/冷门与 Bangumi 每日放送，经实例代理读取".to_string()
                },
                vec![
                    button("刷新", Btn::Ghost, state::discover_retry),
                    if demo_mode {
                        demo_badge_if(true)
                    } else {
                        button("专题推荐", Btn::Secondary, || {
                            state::go(Route::Editorial)
                        })
                    },
                ],
            ))
            .child(dynamic(kind_tabs))
            .child(dynamic(selector_bar))
            .child(dynamic(move || discover_body(demo_mode)))
            .into_element(),
    )
}

fn trial_text_opt(
    label: impl Into<String>,
    active: bool,
    role: AccessibilityRole,
    on_press: impl Fn() + 'static,
) -> AnyElement {
    let label = label.into();
    view()
        .py(px(2.0))
        .px(px(4.0))
        .rounded(px(4.0))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(role)
        .label(label.clone())
        .accessibility_state(AccessibilityState {
            selected: active,
            ..Default::default()
        })
        .hover(|s| s.opacity(0.88))
        .on_press(on_press)
        .child(
            text(label)
                .text_size(px(13.5))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active { accent() } else { muted() }),
        )
        .into_element()
}

fn trial_filter_row(title: &'static str, items: Vec<AnyElement>) -> AnyElement {
    view()
        .flex_row()
        .items_start()
        .gap(px(12.))
        .child(
            text(title)
                .w(px(38.))
                .flex_shrink_0()
                .pt(px(2.))
                .text_size(px(13.))
                .text_color(faint()),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .flex_row()
                .flex_wrap()
                .gap(px(14.))
                .children(items),
        )
        .into_element()
}

fn trial_filter_matrix(expanded: Signal<bool>) -> AnyElement {
    let state_now = state::discover_state().get();
    let kind = state_now.kind;
    let channel_row = trial_filter_row(
        "频道",
        MediaKind::all()
            .into_iter()
            .map(|k| {
                trial_text_opt(k.label(), kind == k, AccessibilityRole::Tab, move || {
                    state::discover_set_kind(k)
                })
            })
            .collect(),
    );

    let mut rows = vec![channel_row];

    match kind {
        MediaKind::Movie => {
            let primary = state_now.movie_primary.clone();
            let region = state_now.movie_region.clone();
            rows.push(trial_filter_row(
                "榜单",
                discover::movie_primaries()
                    .into_iter()
                    .map(|val| {
                        let active = primary == val;
                        trial_text_opt(val, active, AccessibilityRole::Button, move || {
                            state::discover_set_movie_primary(val)
                        })
                    })
                    .collect(),
            ));
            if primary != "全部" {
                rows.push(trial_filter_row(
                    "地区",
                    discover::movie_regions()
                        .into_iter()
                        .map(|val| {
                            let active = region == val;
                            trial_text_opt(val, active, AccessibilityRole::Button, move || {
                                state::discover_set_movie_region(val)
                            })
                        })
                        .collect(),
                ));
            }
        }
        MediaKind::Tv | MediaKind::Show => {
            let show = kind == MediaKind::Show;
            let primary = if show {
                state_now.show_primary.clone()
            } else {
                state_now.tv_primary.clone()
            };
            let secondary = if show {
                state_now.show_secondary.clone()
            } else {
                state_now.tv_secondary.clone()
            };
            let secondaries = if show {
                discover::show_secondaries()
            } else {
                discover::tv_secondaries()
            };
            rows.push(trial_filter_row(
                "榜单",
                ["全部", "最近热门"]
                    .into_iter()
                    .map(|val| {
                        let active = primary == val;
                        trial_text_opt(val, active, AccessibilityRole::Button, move || {
                            state::discover_set_tv_primary(val)
                        })
                    })
                    .collect(),
            ));
            if primary != "全部" {
                rows.push(trial_filter_row(
                    if show { "范围" } else { "地区" },
                    secondaries
                        .into_iter()
                        .map(|(label, val)| {
                            let active = secondary == val;
                            trial_text_opt(label, active, AccessibilityRole::Button, move || {
                                state::discover_set_secondary(val)
                            })
                        })
                        .collect(),
                ));
            }
        }
        MediaKind::Anime => {
            let tab = state_now.anime;
            rows.push(trial_filter_row(
                "分类",
                [AnimeTab::Daily, AnimeTab::Tv, AnimeTab::Movie]
                    .into_iter()
                    .map(|val| {
                        let active = tab == val;
                        trial_text_opt(val.label(), active, AccessibilityRole::Button, move || {
                            state::discover_set_anime(val)
                        })
                    })
                    .collect(),
            ));
        }
    }

    let show_specs = match kind {
        MediaKind::Movie => state_now.movie_primary == "全部",
        MediaKind::Tv => state_now.tv_primary == "全部",
        MediaKind::Show => state_now.show_primary == "全部",
        MediaKind::Anime => state_now.anime != AnimeTab::Daily,
    };

    if show_specs {
        for spec in discover::filter_specs(kind, state_now.anime) {
            let key = spec.key;
            let current_val = state_now.filters.get(key).to_string();
            let opts = spec
                .options
                .into_iter()
                .map(|(label, val)| {
                    let active = current_val == val;
                    trial_text_opt(label, active, AccessibilityRole::Button, move || {
                        state::discover_set_filter(key, &val);
                    })
                })
                .collect();
            rows.push(trial_filter_row(spec.title, opts));
        }
    }

    let collapsible = rows.len() > 4;
    let is_expanded = expanded.get();
    let hidden_active_count = if collapsible && !is_expanded {
        [
            ("type", state_now.filters.type_sel.as_str()),
            ("label", state_now.filters.label.as_str()),
            ("region", state_now.filters.region.as_str()),
            ("year", state_now.filters.year.as_str()),
            ("platform", state_now.filters.platform.as_str()),
            ("sort", state_now.filters.sort.as_str()),
        ]
        .into_iter()
        .filter(|(k, v)| !v.is_empty() && *v != "全部" && !(*k == "sort" && *v == "T"))
        .count()
    } else {
        0
    };
    let visible_rows = if collapsible && !is_expanded {
        rows.into_iter().take(4).collect()
    } else {
        rows
    };

    view()
        .py(px(4.0))
        .gap(px(12.0))
        .pb(px(12.0))
        .children(visible_rows)
        .children(collapsible.then(|| {
            view().w_full().items_center().pt(px(2.0)).child(
                view()
                    .h(px(26.0))
                    .px(px(12.0))
                    .rounded(px(6.0))
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .focusable(true)
                    .focus_visible(keyboard_focus)
                    .role(AccessibilityRole::Button)
                    .label(if is_expanded {
                        "收起筛选项"
                    } else {
                        "展开更多筛选项"
                    })
                    .hover(|s| s.bg(hover()))
                    .on_press(move || expanded.set(!is_expanded))
                    .child(
                        text(if is_expanded {
                            "收起".to_owned()
                        } else if hidden_active_count > 0 {
                            format!("展开 (已选 {hidden_active_count} 项)")
                        } else {
                            "展开".to_owned()
                        })
                        .text_size(px(12.5))
                        .text_color(
                            if hidden_active_count > 0 && !is_expanded {
                                accent()
                            } else {
                                muted()
                            },
                        ),
                    )
                    .child(icon(
                        if is_expanded {
                            Icon::ChevronUp
                        } else {
                            Icon::ChevronDown
                        },
                        13.0,
                        muted,
                    )),
            )
        }))
        .into_element()
}

fn kind_tabs() -> AnyElement {
    let discover = state::discover_state();
    view()
        .flex_row()
        .flex_wrap()
        .gap(px(6.0))
        .children(MediaKind::all().into_iter().map(|kind| {
            let active = discover.get().kind == kind;
            view()
                .h(px(32.0))
                .px(px(14.0))
                .rounded_full()
                .bg(if active {
                    raised()
                } else {
                    alpha(0x000000, 0.0)
                })
                .border_1()
                .border_color(if active {
                    accent_border(0.4)
                } else {
                    alpha(0x000000, 0.0)
                })
                .items_center()
                .justify_center()
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Tab)
                .label(kind.label())
                .accessibility_state(AccessibilityState {
                    selected: active,
                    ..AccessibilityState::default()
                })
                .hover(|s| s.bg(hover()))
                .on_press(move || state::discover_set_kind(kind))
                .child(
                    text(kind.label())
                        .text_size(px(12.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { text_color() } else { muted() }),
                )
                .into_element()
        }))
        .into_element()
}

fn selector_bar() -> AnyElement {
    let discover = state::discover_state();
    let kind = discover.get().kind;
    view()
        .p(px(14.0))
        .rounded(px(RADIUS_CARD))
        .bg(surface())
        .border_1()
        .border_color(border())
        .gap(px(10.0))
        .child(match kind {
            MediaKind::Movie => movie_selector(),
            MediaKind::Tv => tv_selector(false),
            MediaKind::Show => tv_selector(true),
            MediaKind::Anime => anime_selector(),
        })
        .children(match kind {
            MediaKind::Movie if discover.get().movie_primary != "全部" => None,
            MediaKind::Tv | MediaKind::Show if discover.get().tv_primary != "全部" => None,
            MediaKind::Anime if discover.get().anime == AnimeTab::Daily => None,
            _ => Some(filter_bar()),
        })
        .into_element()
}

fn movie_selector() -> AnyElement {
    let discover = state::discover_state();
    let current = discover.get();
    let primary = current.movie_primary.clone();
    let region = current.movie_region.clone();
    view()
        .gap(px(9.0))
        .child(view().flex_row().flex_wrap().gap(px(6.0)).children(
            discover::movie_primaries().into_iter().map(|value| {
                let active = primary == value;
                selector_chip(value, active, move || {
                    state::discover_set_movie_primary(value)
                })
            }),
        ))
        .children((primary != "全部").then(|| {
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(overline("地区"))
                .children(discover::movie_regions().into_iter().map(|value| {
                    let active = region == value;
                    selector_chip(value, active, move || {
                        state::discover_set_movie_region(value)
                    })
                }))
        }))
        .into_element()
}

fn tv_selector(show: bool) -> AnyElement {
    let discover = state::discover_state();
    let state_now = discover.get();
    let primary = if show {
        state_now.show_primary.clone()
    } else {
        state_now.tv_primary.clone()
    };
    let secondary = if show {
        state_now.show_secondary.clone()
    } else {
        state_now.tv_secondary.clone()
    };
    let secondaries = if show {
        discover::show_secondaries()
    } else {
        discover::tv_secondaries()
    };
    view()
        .gap(px(9.0))
        .child(view().flex_row().flex_wrap().gap(px(6.0)).children(
            ["全部", "最近热门"].into_iter().map(|value| {
                let active = primary == value;
                selector_chip(value, active, move || state::discover_set_tv_primary(value))
            }),
        ))
        .children((primary != "全部").then(|| {
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(overline(if show { "范围" } else { "地区" }))
                .children(secondaries.into_iter().map(|(label, value)| {
                    let active = secondary == value;
                    selector_chip(label, active, move || state::discover_set_secondary(value))
                }))
        }))
        .into_element()
}

fn anime_selector() -> AnyElement {
    let discover = state::discover_state();
    let tab = discover.get().anime;
    view()
        .gap(px(9.0))
        .child(
            view().flex_row().flex_wrap().gap(px(6.0)).children(
                [AnimeTab::Daily, AnimeTab::Tv, AnimeTab::Movie]
                    .into_iter()
                    .map(|value| {
                        let active = tab == value;
                        selector_chip(value.label(), active, move || {
                            state::discover_set_anime(value)
                        })
                    }),
            ),
        )
        .into_element()
}

fn selector_chip(label: &'static str, active: bool, on_press: impl Fn() + 'static) -> AnyElement {
    view()
        .h(px(29.0))
        .px(px(11.0))
        .rounded_full()
        .bg(if active { demo_tint() } else { raised() })
        .border_1()
        .border_color(if active {
            accent_border(0.38)
        } else {
            border()
        })
        .items_center()
        .justify_center()
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(label)
        .accessibility_state(AccessibilityState {
            selected: active,
            ..AccessibilityState::default()
        })
        .hover(|s| s.bg(hover()))
        .on_press(on_press)
        .child(
            text(label)
                .text_size(px(11.5))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { accent() } else { muted() }),
        )
        .into_element()
}

fn filter_bar() -> AnyElement {
    let discover = state::discover_state();
    let expanded = signal(String::new());
    dynamic(move || filter_bar_body(&discover.get(), expanded))
}

fn filter_bar_body(state_now: &DiscoverState, expanded: Signal<String>) -> AnyElement {
    let rows =
        discover::filter_specs(state_now.kind, state_now.anime)
            .into_iter()
            .map(|spec| {
                let key = spec.key;
                let title = spec.title;
                let current = discover::filter_label(
                    &discover::filter_specs(state_now.kind, state_now.anime),
                    &state_now.filters,
                    key,
                );
                let active = state_now.filters.get(key) != if key == "sort" { "T" } else { "all" };
                let chip_text = if current == title {
                    title.to_string()
                } else {
                    format!("{title} · {current}")
                };
                let options = spec.options;
                let open = expanded.get() == key;
                let toggle = expanded;
                view()
                    .gap(px(6.0))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                view()
                                    .h(px(26.0))
                                    .px(px(10.0))
                                    .rounded_full()
                                    .bg(if active { demo_tint() } else { hover() })
                                    .border_1()
                                    .border_color(if active {
                                        accent_border(0.35)
                                    } else {
                                        border()
                                    })
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .focusable(true)
                                    .focus_visible(keyboard_focus)
                                    .role(AccessibilityRole::Button)
                                    .label(format!("{title}：{current}"))
                                    .on_press(move || {
                                        if toggle.get() == key {
                                            toggle.set(String::new());
                                        } else {
                                            toggle.set(key.to_string());
                                        }
                                    })
                                    .child(
                                        text(chip_text)
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if active { accent() } else { muted() }),
                                    )
                                    .child(icon(Icon::ChevronDown, 10.0, faint)),
                            )
                            .children((!state_now.filters.is_default() && key == "sort").then(
                                || button("重置筛选", Btn::Ghost, state::discover_reset_filters),
                            )),
                    )
                    .children(open.then(|| {
                        view().flex_row().flex_wrap().gap(px(5.0)).children(
                            options.into_iter().map(|(label, value)| {
                                let selected = state_now.filters.get(key) == value;
                                let label_text = label.clone();
                                view()
                                    .h(px(26.0))
                                    .px(px(9.0))
                                    .rounded(px(7.0))
                                    .bg(if selected { demo_tint() } else { raised() })
                                    .border_1()
                                    .border_color(if selected {
                                        accent_border(0.35)
                                    } else {
                                        alpha(0x000000, 0.0)
                                    })
                                    .items_center()
                                    .justify_center()
                                    .focusable(true)
                                    .focus_visible(keyboard_focus)
                                    .role(AccessibilityRole::Button)
                                    .label(label_text.clone())
                                    .accessibility_state(AccessibilityState {
                                        selected,
                                        ..AccessibilityState::default()
                                    })
                                    .hover(|s| s.bg(hover()))
                                    .on_press(move || {
                                        state::discover_set_filter(key, &value);
                                        toggle.set(String::new());
                                    })
                                    .child(
                                        text(label_text)
                                            .text_size(px(11.0))
                                            .text_color(if selected { accent() } else { muted() }),
                                    )
                                    .into_element()
                            }),
                        )
                    }))
                    .into_element()
            });
    view()
        .gap(px(8.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(overline("筛选"))
                .children((!state_now.filters.is_default()).then(|| {
                    text("条件会在重启后恢复")
                        .text_size(px(10.0))
                        .text_color(faint())
                })),
        )
        .children(rows)
        .into_element()
}

fn discover_body(demo_mode: bool) -> AnyElement {
    let discover = state::discover_state();
    let state_now = discover.get();
    if state_now.kind == MediaKind::Anime && state_now.anime == AnimeTab::Daily {
        return daily_body(demo_mode, &state_now);
    }
    if state_now.phase == LoadPhase::Error && state_now.items.is_empty() {
        return empty_state(
            Icon::Alert,
            "发现页没有加载成功",
            if state_now.error.is_empty() {
                "豆瓣或实例暂时不可达。".to_string()
            } else {
                state_now.error.clone()
            },
            Some(button("重试", Btn::Primary, state::discover_retry)),
        );
    }
    if state_now.phase == LoadPhase::Loading && state_now.items.is_empty() {
        return view()
            .grid()
            .grid_cols(6)
            .gap(px(14.0))
            .children((0..12).map(|_| skeleton_card()))
            .into_element();
    }
    if state_now.items.is_empty() {
        return empty_state(
            Icon::Search,
            "这组条件下没有条目",
            "换一个地区、年代或类型；筛选条件已经记住。",
            Some(button(
                "重置筛选",
                Btn::Secondary,
                state::discover_reset_filters,
            )),
        );
    }
    let session_now = state::session().get_untracked();
    crate::catalog_channels::prefetch_posters(
        &session_now.base,
        &state::settings().get_untracked().channels,
        state_now.items.iter().map(|it| it.poster.as_str()),
    );
    let show_notice =
        !state_now.notice.is_empty() && !(crate::visual_preview::modern_shell() && demo_mode);
    view()
        .gap(px(12.0))
        .children(show_notice.then(|| notice_banner_text(&state_now.notice, false)))
        .child(discover_grid(state_now.items.clone()))
        .children((state_now.phase == LoadPhase::Error).then(|| {
            button(
                format!("{} · 重试", state_now.error),
                Btn::Secondary,
                state::discover_retry,
            )
        }))
        .children((state_now.phase == LoadPhase::Loading).then(|| note("正在更新筛选结果…")))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(format!(
                        "第 {} 页 · {} 条{}",
                        state_now.page + 1,
                        state_now.items.len(),
                        if demo_mode { " · 演示样片" } else { "" }
                    ))
                    .text_size(px(10.5))
                    .text_color(faint()),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .children(state_now.loading_more.then(|| {
                            text("正在加载下一页…")
                                .text_size(px(11.0))
                                .text_color(muted())
                        }))
                        .children(
                            state_now
                                .has_more
                                .then(|| button("加载更多", Btn::Secondary, state::discover_more)),
                        )
                        .children(
                            (!state_now.has_more && !demo_mode)
                                .then(|| text("已到末页").text_size(px(10.5)).text_color(faint())),
                        ),
                ),
        )
        .into_element()
}

fn discover_grid(items: Vec<Item>) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    let count = if trial {
        computed(|| if window().width.0 < 1050.0 { 4 } else { 5 })
    } else {
        columns(180.0, 8)
    };
    dynamic(move || {
        view()
            .grid()
            .grid_cols(count.get())
            .gap(px(if trial { 26.0 } else { 14.0 }))
            .children(items.iter().map(discover_card))
            .into_element()
    })
}

fn discover_card(item: &Item) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    let work = Work {
        title: item.title.clone(),
        year: item.year.clone(),
        poster: item.poster.clone(),
        desc: String::new(),
        genres: if item.kind.is_empty() {
            Vec::new()
        } else {
            vec![item.kind.clone()]
        },
        candidates: Vec::new(),
        weight: 0,
    };
    let open = item.clone();
    let meta = match (item.rate.is_empty(), item.year.is_empty()) {
        (false, false) => format!("{} · {}", item.rate, item.year),
        (false, true) => item.rate.clone(),
        (true, false) => item.year.clone(),
        (true, true) => "暂无评分".to_string(),
    };
    view()
        .gap(px(8.0))
        .rounded(px(RADIUS_CARD))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(format!("{}，{}，去搜索片源", item.title, meta))
        .hover(move |s| if trial { s } else { s.bg(hover()) })
        .active(|s| s.opacity(0.85))
        .on_press(move || state::discover_open_item(&open))
        .child(
            view()
                .w_full()
                .relative()
                .child(poster(&work, true))
                .children((trial && !item.rate.is_empty()).then(|| {
                    view()
                        .absolute()
                        .top(px(6.0))
                        .right(px(6.0))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(match super::site_art::current().rating.as_str() {
                            "medal" => 12.0,
                            "flag" => 2.0,
                            _ => 4.0,
                        }))
                        .bg(badge_fill())
                        .pointer_events(PointerEvents::None)
                        .child(
                            text(item.rate.clone())
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xffffff)),
                        )
                }))
                .children((trial && !item.kind.is_empty()).then(|| {
                    view()
                        .absolute()
                        .right(px(8.0))
                        .bottom(px(6.0))
                        .px(px(5.0))
                        .py(px(1.5))
                        .rounded(px(4.0))
                        .bg(alpha(0x000000, 0.58))
                        .pointer_events(PointerEvents::None)
                        .child(
                            text(item.kind.clone())
                                .text_size(px(10.0))
                                .text_color(rgb(0xffffff)),
                        )
                })),
        )
        .child(
            view()
                .px(px(2.0))
                .gap(px(2.0))
                .child(
                    text(item.title.clone())
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text_color())
                        .number_of_lines(1),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text(if trial && !item.subtitle.is_empty() {
                                format!("{} · {} · 查找片源", item.subtitle, meta)
                            } else {
                                format!("{meta} · 查找片源")
                            })
                            .text_size(px(11.5))
                            .text_color(if !trial && !item.rate.is_empty() {
                                accent()
                            } else {
                                muted()
                            })
                            .truncate()
                            .number_of_lines(1),
                        )
                        .children(
                            (!trial)
                                .then(|| text("去搜索").text_size(px(10.0)).text_color(faint())),
                        ),
                ),
        )
        .into_element()
}

fn daily_body(demo_mode: bool, state_now: &DiscoverState) -> AnyElement {
    if state_now.phase == LoadPhase::Error && state_now.days.is_empty() {
        return empty_state(
            Icon::Alert,
            "每日放送没有加载成功",
            if state_now.error.is_empty() {
                "Bangumi 日历暂时不可达。".to_string()
            } else {
                state_now.error.clone()
            },
            Some(button("重试", Btn::Primary, state::discover_retry)),
        );
    }
    if state_now.phase == LoadPhase::Loading && state_now.days.is_empty() {
        return view()
            .grid()
            .grid_cols(6)
            .gap(px(14.0))
            .children((0..12).map(|_| skeleton_card()))
            .into_element();
    }
    let selected = state_now
        .days
        .iter()
        .find(|day| day.en == state_now.weekday);
    let items = selected.map(|day| day.items.clone()).unwrap_or_default();
    let session_now = state::session().get_untracked();
    crate::catalog_channels::prefetch_posters(
        &session_now.base,
        &state::settings().get_untracked().channels,
        state_now.items.iter().map(|it| it.poster.as_str()),
    );
    let show_notice =
        !state_now.notice.is_empty() && !(crate::visual_preview::modern_shell() && demo_mode);
    view()
        .gap(px(12.0))
        .children(show_notice.then(|| notice_banner_text(&state_now.notice, false)))
        .child(view().flex_row().flex_wrap().gap(px(5.0)).children(
            discover::weekday_order().into_iter().map(|en| {
                let active = state_now.weekday == en;
                let count = state_now
                    .days
                    .iter()
                    .find(|day| day.en == en)
                    .map(|day| day.items.len())
                    .unwrap_or(0);
                view()
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded_full()
                    .bg(if active {
                        raised()
                    } else {
                        alpha(0x000000, 0.0)
                    })
                    .border_1()
                    .border_color(if active {
                        accent_border(0.4)
                    } else {
                        alpha(0x000000, 0.0)
                    })
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .focusable(true)
                    .focus_visible(keyboard_focus)
                    .role(AccessibilityRole::Tab)
                    .label(format!("{}，{} 部", discover::weekday_cn(en), count))
                    .accessibility_state(AccessibilityState {
                        selected: active,
                        ..AccessibilityState::default()
                    })
                    .hover(|s| s.bg(hover()))
                    .on_press(move || state::discover_set_weekday(en))
                    .child(
                        text(discover::weekday_cn(en))
                            .text_size(px(11.5))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active { text_color() } else { muted() }),
                    )
                    .children((count > 0 || demo_mode).then(|| {
                        text(count.to_string())
                            .text_size(px(9.5))
                            .text_color(faint())
                    }))
                    .into_element()
            }),
        ))
        .child(
            text(format!(
                "{} · {} 部放送{}",
                discover::weekday_cn(&state_now.weekday),
                items.len(),
                if demo_mode {
                    " · 演示样片"
                } else {
                    " · 来自 Bangumi 日历"
                }
            ))
            .text_size(px(10.5))
            .text_color(faint()),
        )
        .children(if items.is_empty() {
            Some(empty_state(
                Icon::History,
                "这一天没有放送条目",
                "切换星期；空的一天不会伪造番名或时间。",
                None,
            ))
        } else {
            Some(discover_grid(items))
        })
        .into_element()
}

fn notice_banner_text(text_value: &str, danger: bool) -> AnyElement {
    let (fg, bg, border) = if danger {
        (
            crate::ui::theme::danger(),
            danger_tint(),
            danger_border(0.3),
        )
    } else {
        (accent(), demo_tint(), accent_border(0.3))
    };
    view()
        .p(px(11.0))
        .rounded(px(9.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(
            text(text_value.to_string())
                .text_size(px(11.0))
                .text_color(fg)
                .line_height(nsh_core::LineHeight::Multiple(1.5))
                .number_of_lines(2),
        )
        .into_element()
}

// -------------------------------- detail --------------------------------

pub fn detail_page() -> AnyElement {
    dynamic(detail_body)
}

fn detail_body() -> AnyElement {
    let detail = state::detail_state();
    let session = state::session();
    let work = detail.get().work.clone();
    let Some(work) = work else {
        return page_scroll(empty_state(
            Icon::Film,
            "没有选中的作品".to_owned(),
            "回到搜索重新选择。".to_owned(),
            Some(button("返回".to_owned(), Btn::Secondary, state::back)),
        ));
    };
    let source = detail.get().source.clone();
    let candidate = detail
        .get()
        .detail
        .clone()
        .or_else(|| work.candidates.iter().find(|c| c.source == source).cloned());
    let Some(candidate) = candidate else {
        return page_scroll(empty_state(
            Icon::Alert,
            "这个片源没有详情".to_owned(),
            "回到搜索换一个来源。".to_owned(),
            Some(button("返回".to_owned(), Btn::Secondary, state::back)),
        ));
    };
    let key = candidate.key();
    let duanju_mode = detail.get().duanju || source_browse::looks_like_duanju(&candidate.kind);
    let is_fav = state::library().get().is_favorite(&key);
    let progress = state::library()
        .get()
        .progress_for(&key)
        .filter(|p| p.episode_index < candidate.episode_count().max(1) && !p.completed())
        .cloned();
    let selected = detail
        .get()
        .selected_episode
        .min(candidate.episode_count().saturating_sub(1));
    let episode_count = candidate.episode_count();
    let has_progress = progress.is_some();
    let detail_error = if detail.get().phase == LoadPhase::Error {
        Some(detail.get().error.clone())
    } else {
        None
    };
    let loading = detail.get().phase == LoadPhase::Loading;
    let demo_mode = session.get().demo();
    let preview = crate::visual_preview::styled();
    let trial = crate::visual_preview::modern_shell();
    let has_banner =
        trial && demo_mode && !crate::visual_preview::art(&work.title, true).is_empty();
    let selection_panel = if trial {
        view()
            .w(move || {
                px(if window().width.0 < 1180.0 {
                    286.0
                } else {
                    326.0
                })
            })
            .min_w(px(300.0))
            .flex_shrink_0()
            .p(px(16.0))
            .rounded(px(12.0))
            .bg(rail_bg())
            .border_1()
            .border_color(sidebar_border())
            .gap(px(12.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        text("详情 · 选集")
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(text_color()),
                    )
                    .child(
                        view()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(rail_panel())
                            .child(
                                text(format!("共 {} 集", episode_count))
                                    .text_size(px(11.0))
                                    .text_color(muted()),
                            ),
                    ),
            )
            .child(
                view()
                    .gap(px(6.0))
                    .child(
                        text("切换片源线路")
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(faint()),
                    )
                    .child(source_tabs(&work, &candidate)),
            )
            .children(session.get().connected().then(|| {
                let topic = (work.title.clone(), work.year.clone());
                button("作品资料与影评", Btn::Secondary, move || {
                    state::go(Route::WorkInfo(topic.0.clone(), topic.1.clone()))
                })
            }))
            .children(
                (session.get().connected() && session.get().chat.details).then(|| {
                    let topic = (work.title.clone(), work.year.clone(), selected);
                    button("问问这部作品", Btn::Secondary, move || {
                        state::go(Route::Chat(Some(topic.clone())))
                    })
                }),
            )
            .children((episode_count > 0).then(|| {
                view()
                    .p(px(13.0))
                    .rounded(px(14.0))
                    .bg(rail_panel())
                    .gap(px(10.0))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text(format!("选集 (1-{})", episode_count))
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text_color()),
                            )
                            .child(
                                text(candidate.episode_title(selected))
                                    .text_size(px(11.0))
                                    .text_color(accent())
                                    .max_w(px(180.0))
                                    .truncate()
                                    .number_of_lines(1),
                            ),
                    )
                    .child(episode_grid(&candidate, selected, progress.as_ref(), 5))
            }))
            .children((episode_count == 0).then(|| {
                empty_state(
                    Icon::Alert,
                    "这个片源没有剧集地址".to_owned(),
                    if demo_mode {
                        "演示媒体可能缺失；请确认项目 media 目录存在，或设置 MOONTV_MEDIA_DIR。"
                            .to_owned()
                    } else {
                        "实例返回的详情没有播放地址。可以换一个片源，或稍后重试。".to_owned()
                    },
                    Some(button("换一个片源".to_owned(), Btn::Secondary, {
                        let work = work.clone();
                        let current = candidate.source.clone();
                        move || {
                            if let Some(next) = work.candidates.iter().find(|c| c.source != current)
                            {
                                state::select_source(next.source.clone());
                            }
                        }
                    })),
                )
            }))
            .into_element()
    } else {
        view()
            .w(move || {
                let available = (window().width.0 - sidebar_width() - PAGE_PAD * 2.0).max(320.0);
                px(if window().width.0 < 1180.0 {
                    available
                } else {
                    340.0
                })
            })
            .min_w(px(300.0))
            .flex_shrink_0()
            .p(px(14.0))
            .rounded(px(RADIUS_CARD))
            .bg(if preview {
                preview_surface()
            } else {
                surface()
            })
            .border_1()
            .border_color(if preview { preview_surface() } else { border() })
            .gap(px(10.0))
            .child(section_header(
                if preview { "片源与选集" } else { "选集" }.to_owned(),
                Some(format!(
                    "当前源：{} · 共 {} 集{}",
                    candidate.source_name,
                    episode_count,
                    if candidate.remarks.is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", candidate.remarks)
                    }
                )),
                None,
            ))
            .child(
                text("片源".to_owned())
                    .text_size(px(10.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(faint()),
            )
            .child(source_tabs(&work, &candidate))
            .child(episode_grid(&candidate, selected, progress.as_ref(), 2))
            .children((episode_count == 0).then(|| {
                empty_state(
                    Icon::Alert,
                    "这个片源没有剧集地址".to_owned(),
                    if demo_mode {
                        "演示媒体可能缺失；请确认项目 media 目录存在，或设置 MOONTV_MEDIA_DIR。"
                            .to_owned()
                    } else {
                        "实例返回的详情没有播放地址。可以换一个片源，或稍后重试。".to_owned()
                    },
                    Some(button("换一个片源".to_owned(), Btn::Secondary, {
                        let work = work.clone();
                        let current = candidate.source.clone();
                        move || {
                            if let Some(next) = work.candidates.iter().find(|c| c.source != current)
                            {
                                state::select_source(next.source.clone());
                            }
                        }
                    })),
                )
            }))
            .into_element()
    };
    page_scroll(
        view()
            .gap(px(18.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(9.0))
                    .child(button("返回".to_owned(), Btn::Ghost, state::back))
                    .child(
                        text(work.title.clone())
                            .text_size(px(12.0))
                            .text_color(faint())
                            .number_of_lines(1),
                    )
                    .children(demo_mode.then(demo_chip)),
            )
            .children(has_banner.then(|| {
                let favorite = candidate.clone();
                trial_banner(
                    &work,
                    vec![
                        button_enabled(
                            if episode_count == 0 {
                                "没有可用剧集"
                            } else {
                                "播放本集"
                            },
                            Btn::Primary,
                            move || episode_count == 0,
                            move || {
                                if episode_count > 0 {
                                    state::play_selected(selected);
                                }
                            },
                        ),
                        button(
                            if is_fav { "已收藏" } else { "收藏" },
                            Btn::Secondary,
                            move || state::toggle_favorite(&favorite),
                        ),
                    ],
                )
            }))
            .child(
                view()
                    .relative()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(18.0))
                    .items_start()
                    .children(
                        (preview && !crate::visual_preview::modern_shell()).then(|| {
                            let backdrop = crate::visual_preview::art(&work.title, true);
                            view()
                                .absolute()
                                .top(px(0.0))
                                .left(px(0.0))
                                .right(px(0.0))
                                .h(px(260.0))
                                .overflow_hidden()
                                .rounded(px(10.0))
                                .pointer_events(PointerEvents::None)
                                .children((!backdrop.is_empty()).then(|| {
                                    image(backdrop)
                                        .size_full()
                                        .object_fit(ResizeMode::Cover)
                                        .opacity(0.26)
                                }))
                                .child(
                                    view()
                                        .absolute()
                                        .size_full()
                                        .bg_linear_to_b()
                                        .gradient_from(alpha(0x101116, 0.35))
                                        .gradient_to(preview_bg()),
                                )
                        }),
                    )
                    .child(
                        view()
                            .w(move || {
                                px(if !preview {
                                    210.0
                                } else if window().width.0 < 1180.0 {
                                    136.0
                                } else {
                                    174.0
                                })
                            })
                            .flex_shrink_0()
                            .child(poster(&work, false)),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(320.0))
                            .gap(px(12.0))
                            .child(
                                text(if has_banner {
                                    "剧情简介".to_owned()
                                } else {
                                    work.title.clone()
                                })
                                .text_size(px(if has_banner {
                                    22.0
                                } else if preview {
                                    30.0
                                } else {
                                    34.0
                                }))
                                .font_weight(FontWeight::BOLD)
                                .text_color(text_color())
                                .line_height(nsh_core::LineHeight::Multiple(1.15)),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .children(
                                        (!work.year.is_empty())
                                            .then(|| chip(work.year.clone(), muted(), raised())),
                                    )
                                    .children(
                                        work.genres
                                            .iter()
                                            .take(3)
                                            .map(|genre| chip(genre.clone(), muted(), raised())),
                                    )
                                    .child(chip(
                                        format!("{} 个片源", work.candidates.len()),
                                        muted(),
                                        raised(),
                                    )),
                            )
                            .child(
                                text(if candidate.desc.is_empty() {
                                    "这个实例没有返回简介。".to_owned()
                                } else {
                                    candidate.desc.clone()
                                })
                                .text_size(px(12.5))
                                .text_color(muted())
                                .line_height(nsh_core::LineHeight::Multiple(1.7))
                                .max_w(px(760.0))
                                .number_of_lines(6),
                            )
                            .children(loading.then(|| {
                                text("正在刷新详情…".to_owned())
                                    .text_size(px(11.0))
                                    .text_color(faint())
                            }))
                            .children(detail_error.map(|why| {
                                view()
                                    .p(px(10.0))
                                    .rounded(px(8.0))
                                    .bg(danger_tint())
                                    .border_1()
                                    .border_color(danger_border(0.3))
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        text(why)
                                            .flex_1()
                                            .text_size(px(11.5))
                                            .text_color(danger())
                                            .number_of_lines(2),
                                    )
                                    .child(button("重试", Btn::Ghost, state::fetch_detail))
                            }))
                            .children(progress.clone().map(|entry| {
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        text(format!(
                                            "上次看到 {} · {}",
                                            entry.episode_title,
                                            format_time(entry.position)
                                        ))
                                        .text_size(px(11.5))
                                        .text_color(accent()),
                                    )
                                    .child(button("继续这一集", Btn::Primary, move || {
                                        state::resume_progress(&entry)
                                    }))
                            }))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(9.0))
                                    .children((!has_banner).then(|| {
                                        button_enabled(
                                            if episode_count == 0 {
                                                "没有可用剧集".to_owned()
                                            } else {
                                                "播放本集".to_owned()
                                            },
                                            if has_progress {
                                                Btn::Secondary
                                            } else {
                                                Btn::Primary
                                            },
                                            move || {
                                                crate::visual_preview::modern_shell()
                                                    && episode_count == 0
                                            },
                                            move || {
                                                if episode_count > 0 {
                                                    state::play_selected(selected);
                                                }
                                            },
                                        )
                                    }))
                                    .children(
                                        (duanju_mode
                                            && episode_count > 0
                                            && !state::settings().get().disable_portrait)
                                            .then(|| {
                                                let candidate = candidate.clone();
                                                button("竖屏连播", Btn::Secondary, move || {
                                                    if episode_count > 0 {
                                                        state::start_playback_portrait(
                                                            &candidate, selected,
                                                        );
                                                    }
                                                })
                                            }),
                                    )
                                    .children((!has_banner).then(|| {
                                        button(
                                            if is_fav {
                                                "已收藏".to_owned()
                                            } else {
                                                "收藏".to_owned()
                                            },
                                            Btn::Secondary,
                                            {
                                                let candidate = candidate.clone();
                                                move || state::toggle_favorite(&candidate)
                                            },
                                        )
                                    })),
                            ),
                    )
                    .child(selection_panel),
            ),
    )
}

fn divider_line() -> AnyElement {
    view().w_full().h(px(1.0)).bg(line()).into_element()
}

fn source_tabs(work: &Work, current: &Candidate) -> AnyElement {
    let preview = crate::visual_preview::styled();
    view()
        .gap(px(6.0))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(7.0))
                .children(work.candidates.iter().map(|candidate| {
                    let active = candidate.source == current.source;
                    let source = candidate.source.clone();
                    view()
                        .h(px(32.0))
                        .px(px(11.0))
                        .rounded(px(8.0))
                        .bg(if active && preview {
                            crate::ui::theme::selected()
                        } else if active {
                            raised()
                        } else {
                            alpha(0x000000, 0.0)
                        })
                        .border_1()
                        .border_color(if active && preview {
                            accent_border(0.55)
                        } else if active {
                            accent_border(0.45)
                        } else {
                            border()
                        })
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .focusable(true)
                        .focus_visible(keyboard_focus)
                        .focus(move |s| {
                            if preview {
                                s.ring(px(2.0)).ring_color(preview_focus())
                            } else {
                                s
                            }
                        })
                        .role(AccessibilityRole::Button)
                        .label(candidate.source_name.clone())
                        .accessibility_state(AccessibilityState {
                            selected: active,
                            ..AccessibilityState::default()
                        })
                        .hover(|s| s.bg(hover()))
                        .on_press(move || state::select_source(source.clone()))
                        .child(
                            text(format!(
                                "{}{}",
                                candidate.source_name,
                                if active { " · 当前" } else { "" }
                            ))
                            .text_size(px(11.5))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active { text_color() } else { muted() })
                            .max_w(px(160.0))
                            .truncate(),
                        )
                        .child(
                            text(format!("{} 集", candidate.episode_count()))
                                .text_size(px(10.0))
                                .text_color(faint()),
                        )
                        .into_element()
                })),
        )
        .into_element()
}

fn episode_grid(
    candidate: &Candidate,
    selected: usize,
    progress: Option<&ProgressEntry>,
    cols: u16,
) -> AnyElement {
    let count = if state::session().get_untracked().guest() {
        candidate.episode_count()
    } else {
        candidate.episodes.len()
    };
    if count == 0 {
        return view().into_element();
    }
    let candidate = candidate.clone();
    let progress = progress.cloned();
    let preview = crate::visual_preview::styled();
    let trial = crate::visual_preview::modern_shell();
    dynamic(move || {
        let rules = state::settings().get().episode_filter;
        let show = rules.matcher();
        let indices = (0..count)
            .filter(|&i| show(&candidate.episode_title(i)))
            .collect::<Vec<_>>();
        if indices.is_empty() {
            return text("当前过滤规则隐藏了所有剧集，可在播放设置调整")
                .text_color(muted())
                .into_element();
        }
        view()
            .grid()
            .grid_cols(cols)
            .gap(px(if trial { 8.0 } else { 7.0 }))
            .children(indices.into_iter().map(|index| {
                let active = index == selected;
                let last = progress
                    .as_ref()
                    .is_some_and(|entry| entry.episode_index == index);
                let candidate = candidate.clone();
                let candidate_for_press = candidate.clone();
                if trial && cols >= 4 {
                    return view()
                        .h(px(46.0))
                        .rounded(px(5.0))
                        .relative()
                        .bg(if active { ep_cell_active() } else { ep_cell() })
                        .items_center()
                        .justify_center()
                        .focusable(true)
                        .focus_visible(keyboard_focus)
                        .role(AccessibilityRole::Button)
                        .test_id(&format!("detail-episode-{}", index + 1))
                        .label(candidate.episode_title(index))
                        .accessibility_state(AccessibilityState {
                            selected: active,
                            ..Default::default()
                        })
                        .hover(|s| s.bg(hover()))
                        .on_press(move || state::start_playback(&candidate_for_press, index))
                        .child(
                            text(format!("{}", index + 1))
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if active { accent() } else { text_color() }),
                        )
                        .children(last.then(|| {
                            view()
                                .absolute()
                                .top(px(2.0))
                                .right(px(2.0))
                                .px(px(3.5))
                                .py(px(0.5))
                                .rounded(px(3.0))
                                .bg(badge_fill())
                                .pointer_events(PointerEvents::None)
                                .child(
                                    text("续")
                                        .text_size(px(8.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0xffffff)),
                                )
                        }))
                        .into_element();
                }
                view()
                    .h(px(42.0))
                    .px(px(9.0))
                    .rounded(px(8.0))
                    .bg(if active && preview {
                        crate::ui::theme::selected()
                    } else if active {
                        raised()
                    } else {
                        surface()
                    })
                    .border_1()
                    .border_color(if active && preview {
                        accent_border(0.55)
                    } else if active {
                        accent_border(0.5)
                    } else {
                        line()
                    })
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .focusable(true)
                    .focus_visible(keyboard_focus)
                    .focus(move |s| {
                        if preview {
                            s.ring(px(2.0)).ring_color(preview_focus())
                        } else {
                            s
                        }
                    })
                    .role(AccessibilityRole::Button)
                    .label(candidate.episode_title(index))
                    .accessibility_state(AccessibilityState {
                        selected: active,
                        ..Default::default()
                    })
                    .hover(|s| s.bg(hover()))
                    .on_press(move || state::start_playback(&candidate_for_press, index))
                    .child(
                        text(format!("{:02}", index + 1))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if active && preview {
                                preview_accent()
                            } else if active {
                                accent()
                            } else {
                                faint()
                            }),
                    )
                    .child(
                        text(candidate.episode_title(index))
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(11.0))
                            .text_color(if active { text_color() } else { muted() })
                            .truncate()
                            .number_of_lines(1),
                    )
                    .children((trial && active).then(|| icon(Icon::Check, 13.0, accent)))
                    .children((last && !(trial && active)).then(|| {
                        view().size(px(4.0)).rounded_full().bg(if preview {
                            preview_accent()
                        } else {
                            accent()
                        })
                    }))
                    .into_element()
            }))
            .into_element()
    })
}

// ------------------------------ favorites -------------------------------

#[derive(Clone, Copy)]
struct ListManager {
    list: crate::model::LibraryList,
    active: Signal<bool>,
    selection: Signal<crate::model::LibrarySelection>,
    confirming: Signal<bool>,
}

impl ListManager {
    fn new(list: crate::model::LibraryList) -> Self {
        Self {
            list,
            active: signal(false),
            selection: signal(Default::default()),
            confirming: signal(false),
        }
    }

    fn toolbar(self, visible: Memo<crate::model::LibrarySelection>) -> AnyElement {
        dynamic(move || {
            if !self.active.get() {
                return button("管理", Btn::Secondary, move || self.active.set(true));
            }
            let selection = self.selection.get();
            let count = selection.len();
            let confirming = self.confirming.get();
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .children((!confirming).then(|| {
                    button("全选当前列表", Btn::Secondary, move || {
                        self.selection.set(visible.get_untracked())
                    })
                }))
                .child(button_enabled(
                    if confirming {
                        format!("确认删除 {count} 项")
                    } else {
                        format!("删除所选 ({count})")
                    },
                    Btn::Danger,
                    move || count == 0,
                    move || {
                        if confirming {
                            state::delete_library_selection(self.list, selection.clone());
                            self.selection.set(Default::default());
                            self.confirming.set(false);
                            self.active.set(false);
                        } else {
                            self.confirming.set(true);
                        }
                    },
                ))
                .child(button("取消", Btn::Ghost, move || {
                    self.active.set(false);
                    self.confirming.set(false);
                    self.selection.set(Default::default());
                }))
                .into_element()
        })
    }

    fn choice(self, key: String, stamp: u64) -> AnyElement {
        dynamic(move || {
            if !self.active.get() {
                return view().into_element();
            }
            let selected = self.selection.get().get(&key) == Some(&stamp);
            let key = key.clone();
            button_enabled(
                if selected { "已选中" } else { "选择" },
                if selected {
                    Btn::Primary
                } else {
                    Btn::Secondary
                },
                move || self.confirming.get(),
                move || {
                    let mut current = self.selection.get();
                    if selected {
                        current.remove(&key);
                    } else {
                        current.insert(key.clone(), stamp);
                    }
                    self.selection.set(current);
                },
            )
        })
    }
}

fn library_tabs(
    labels: &'static [&'static str],
    selected: Signal<usize>,
    manager: ListManager,
) -> AnyElement {
    dynamic(move || {
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(5.0))
            .children(labels.iter().enumerate().map(|(i, &label)| {
                button_enabled(
                    label,
                    if selected.get() == i {
                        Btn::Primary
                    } else {
                        Btn::Secondary
                    },
                    move || manager.active.get(),
                    move || selected.set(i),
                )
            }))
            .into_element()
    })
}

fn favorite_groups(manager: ListManager, chosen: Signal<String>) -> AnyElement {
    let draft = signal(String::new());
    let confirm = signal(false);
    let change = move |rename: bool| {
        let name = draft.get_untracked().trim().to_owned();
        let mut lib = state::library().get_untracked();
        if name.is_empty() || name.chars().count() > 60 || lib.favorite_groups.contains_key(&name) {
            state::toast("请输入 1–60 字的未使用分组名称", ToastTone::Info);
            return;
        }
        let keys = if rename {
            let Some(keys) = lib.favorite_groups.remove(&chosen.get_untracked()) else {
                return;
            };
            keys
        } else {
            Default::default()
        };
        lib.favorite_groups.insert(name.clone(), keys);
        state::library().set(lib);
        state::save_library_now();
        chosen.set(name);
        draft.set(String::new());
        confirm.set(false);
    };
    view()
        .gap(px(6.))
        .child(field_label("本机收藏分组"))
        .child(dynamic(move || {
            let names = state::library().get().favorite_groups.into_keys();
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(6.))
                .children(std::iter::once(String::new()).chain(names).map(|name| {
                    let label = if name.is_empty() {
                        "全部分组".into()
                    } else {
                        name.clone()
                    };
                    button(
                        label,
                        if chosen.get() == name {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        move || {
                            chosen.set(name.clone());
                            manager.selection.set(Default::default());
                            manager.confirming.set(false);
                            confirm.set(false);
                        },
                    )
                }))
                .into_element()
        }))
        .child(dynamic(move || {
            if !manager.active.get() {
                return view().into_element();
            }
            let groups = state::library().get().favorite_groups;
            let selected = manager.selection.get();
            let active = chosen.get();
            view()
                .gap(px(5.))
                .child(field(
                    "分组名称",
                    draft,
                    "新建或更名",
                    false,
                    |_| {},
                    move || change(false),
                ))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(5.))
                        .child(button("新建分组", Btn::Secondary, move || {
                            change(false)
                        }))
                        .children((!active.is_empty()).then(|| {
                            button("重命名当前分组", Btn::Secondary, move || {
                                change(true)
                            })
                        }))
                        .children((!active.is_empty()).then(|| {
                            button(
                                if confirm.get() {
                                    "确认删除分组，保留作品"
                                } else {
                                    "删除分组"
                                },
                                Btn::Ghost,
                                move || {
                                    if !confirm.get_untracked() {
                                        confirm.set(true);
                                        return;
                                    }
                                    state::library().update(|l| {
                                        l.favorite_groups.remove(&chosen.get_untracked());
                                    });
                                    state::save_library_now();
                                    chosen.set(String::new());
                                    confirm.set(false);
                                },
                            )
                        })),
                )
                .children((!selected.is_empty()).then(|| {
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(5.))
                        .children(groups.into_keys().map(move |name| {
                            button(format!("加入「{name}」"), Btn::Secondary, move || {
                                let selected = manager.selection.get_untracked();
                                state::library().update(|l| {
                                    let keys = l
                                        .favorites
                                        .iter()
                                        .filter(|f| selected.get(&f.key) == Some(&f.saved_at))
                                        .map(|f| f.key.clone())
                                        .collect::<Vec<_>>();
                                    if let Some(g) = l.favorite_groups.get_mut(&name) {
                                        g.extend(keys);
                                    }
                                });
                                state::save_library_now();
                                manager.selection.set(Default::default());
                            })
                        }))
                        .children((!active.is_empty()).then(|| {
                            button("从当前分组移除所选", Btn::Ghost, move || {
                                let selected = manager.selection.get_untracked();
                                state::library().update(|l| {
                                    if let Some(g) =
                                        l.favorite_groups.get_mut(&chosen.get_untracked())
                                    {
                                        g.retain(|k| !selected.contains_key(k));
                                    }
                                });
                                state::save_library_now();
                                manager.selection.set(Default::default());
                            })
                        }))
                }))
                .into_element()
        }))
        .into_element()
}

pub fn favorites_page() -> AnyElement {
    let manager = ListManager::new(crate::model::LibraryList::Favorites);
    let session = state::session();
    let demo_mode = session.get().demo();
    let connected = session.get().connected();
    let updates = signal(std::collections::BTreeMap::<String, u64>::new());
    if connected && !demo_mode {
        let owner = session.get_untracked();
        spawn(async move {
            if let Ok(rows) = crate::api::notifications(&owner.base, &owner.token).await
                && state::session().get_untracked().generation == owner.generation
            {
                updates.set(crate::api::unread_favorite_updates(&rows));
            }
        });
    }
    let library = state::library();
    let count = columns(220.0, 6);
    let kind = signal(0usize);
    let sort = signal(0usize);
    let chosen_group = signal(String::new());
    let query = signal(String::new());
    let entries = computed(move || {
        let lib = library
            .get()
            .visible_for_base(&state::session().get().base)
            .for_source_scope(false);
        let mut entries = lib.favorites;
        if let Some(group) = lib.favorite_groups.get(&chosen_group.get()) {
            entries.retain(|e| group.contains(&e.key));
        }
        let q = query.get().trim().to_lowercase();
        let k = kind.get();
        entries.retain(|e| {
            let live =
                crate::live::station_key(&e.source, &e.id).is_some() || e.wire["origin"] == "live";
            let group = match k {
                1 => !live,
                2 => live,
                3 => e.wire["is_completed"] == true,
                4 => e.synced != Some(true),
                _ => true,
            };
            group
                && (q.is_empty()
                    || [&e.title, &e.source_name, &e.source]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&q)))
        });
        match sort.get() {
            1 => entries.sort_by(|a, b| a.title.cmp(&b.title)),
            2 => entries.sort_by(|a, b| {
                a.source_name
                    .cmp(&b.source_name)
                    .then(b.saved_at.cmp(&a.saved_at))
            }),
            _ => entries.sort_by_key(|e| std::cmp::Reverse(e.saved_at)),
        };
        entries
    });
    let visible = computed(move || {
        entries
            .get()
            .into_iter()
            .map(|e| (e.key, e.saved_at))
            .collect()
    });
    let list =
        dynamic(move || {
            let lib = library
                .get()
                .visible_for_base(&state::session().get().base)
                .for_source_scope(false);
            if lib.favorites.is_empty() {
                return empty_state(
                    Icon::Bookmark,
                    "本机片单还是空的".to_owned(),
                    if demo_mode {
                        "演示模式只保存本机片单；去搜索演示片单，打开详情后点收藏。".to_owned()
                    } else {
                        "在搜索或详情页收藏；真实实例同步状态会逐条标注。".to_owned()
                    },
                    Some(button(
                        "去搜索".to_owned(),
                        Btn::Primary,
                        state::open_search,
                    )),
                );
            }
            let entries = entries.get();
            let total = entries.len();
            if total == 0 {
                return text("没有符合筛选条件的收藏")
                    .text_color(muted())
                    .into_element();
            }
            view()
                .gap(px(14.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            text(move || format!("{total} 部作品"))
                                .text_size(px(12.0))
                                .text_color(muted()),
                        )
                        .children((!demo_mode && connected).then(|| {
                            text("按每张卡的标注区分已同步与仅本机".to_owned())
                                .text_size(px(10.5))
                                .text_color(faint())
                        })),
                )
                .child(view().grid().grid_cols(count.get()).gap(px(16.0)).children(
                    entries.iter().map(|entry| {
                        let work = work_from_favorite(entry);
                        let key = entry.key.clone();
                        let synced = entry.synced;
                        view()
                            .gap(px(7.0))
                            .child(work_card(&work, None))
                            .children(
                                entry.wire["vod_remarks"]
                                    .as_str()
                                    .filter(|s| !s.is_empty())
                                    .map(|s| {
                                        text(s.to_owned()).text_color(muted()).number_of_lines(1)
                                    }),
                            )
                            .children(
                                (entry.wire["is_completed"] == true)
                                    .then(|| chip("已完结", success(), success_tint())),
                            )
                            .children(
                                updates
                                    .get()
                                    .get(&entry.key)
                                    .map(|n| chip(format!("更新至 {n} 集"), accent(), demo_tint())),
                            )
                            .child(manager.choice(entry.key.clone(), entry.saved_at))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(if demo_mode {
                                        chip("本机 · 演示".to_owned(), accent(), demo_tint())
                                    } else {
                                        match synced {
                                            Some(true) => {
                                                chip("已同步".to_owned(), success(), success_tint())
                                            }
                                            Some(false) => {
                                                chip("仅本机".to_owned(), danger(), danger_tint())
                                            }
                                            None => chip("本机".to_owned(), muted(), raised()),
                                        }
                                    })
                                    .child(button("移除".to_owned(), Btn::Ghost, move || {
                                        state::remove_favorite(&key)
                                    })),
                            )
                            .into_element()
                    }),
                ))
                .into_element()
        });
    page_scroll(
        view()
            .gap(px(18.0))
            .child(page_head(
                "收藏".to_owned(),
                if demo_mode {
                    "演示资料的本机片单；不会与账号数据混在一起".to_owned()
                } else {
                    "本机片单；连接实例时尝试同步，失败会明确标注".to_owned()
                },
                if connected && !demo_mode {
                    vec![button(
                        "从实例刷新".to_owned(),
                        Btn::Secondary,
                        state::refresh_favorites_from_instance,
                    )]
                } else {
                    vec![demo_badge_if(demo_mode)]
                },
            ))
            .child(field(
                "查找收藏",
                query,
                "标题或片源",
                false,
                move |_| {
                    manager.selection.set(Default::default());
                    manager.confirming.set(false);
                },
                || {},
            ))
            .child(library_tabs(
                &["全部", "点播", "直播", "已完结", "仅本机"],
                kind,
                manager,
            ))
            .child(library_tabs(
                &["最近收藏", "标题顺序", "按片源"],
                sort,
                manager,
            ))
            .child(favorite_groups(manager, chosen_group))
            .child(manager.toolbar(visible))
            .child(list)
            .into_element(),
    )
}

// ------------------------------- history --------------------------------

pub fn history_page() -> AnyElement {
    let library = state::library();
    let session = state::session();
    let manager = ListManager::new(crate::model::LibraryList::History);
    let demo_mode = session.get().demo();
    let trial = crate::visual_preview::modern_shell();
    let age = signal(0usize);
    let time = nsh_core::time::unix_ms() as u64;
    let records = computed(move || {
        let days = match age.get() {
            1 => 30,
            2 => 90,
            3 => 180,
            _ => 0,
        };
        library
            .get()
            .visible_for_base(&state::session().get().base)
            .for_source_scope(false)
            .progress
            .into_iter()
            .filter(|p| {
                days == 0
                    || (p.updated_at > 0 && time.saturating_sub(p.updated_at) > days * 86400000)
            })
            .collect::<Vec<_>>()
    });
    let visible = computed(move || {
        records
            .get()
            .into_iter()
            .map(|p| (p.key, p.updated_at))
            .collect()
    });
    let list = dynamic(move || {
        let lib = library.get();
        if lib.progress.is_empty() {
            return empty_state(
                Icon::History,
                if trial {
                    "还没有在追的内容".to_owned()
                } else {
                    "还没有观看历史".to_owned()
                },
                "播放、暂停、切集和退出时会写入本机进度；这里按最近一次观看排序。".to_owned(),
                Some(button(
                    if trial {
                        "去片库看看".to_owned()
                    } else {
                        "去搜索".to_owned()
                    },
                    Btn::Primary,
                    if trial {
                        state::open_discover
                    } else {
                        state::open_search
                    },
                )),
            );
        }
        let records = records.get();
        if records.is_empty() {
            return text("此时间范围没有观看记录")
                .text_color(muted())
                .into_element();
        }
        view()
            .gap(px(10.0))
            .children(
                records
                    .iter()
                    .map(|entry| history_row(entry, demo_mode, manager)),
            )
            .into_element()
    });
    page_scroll(
        view()
            .gap(px(16.0))
            .child(page_head(
                if trial {
                    "观看历史".to_owned()
                } else {
                    "历史".to_owned()
                },
                if demo_mode {
                    "演示资料的本机记录；账号资料与演示资料分开保存".to_owned()
                } else {
                    "本机优先；连接实例后进度会同步，失败的行标“仅本机”".to_owned()
                },
                vec![manager.toolbar(visible)],
            ))
            .child(library_tabs(
                &["全部记录", "30 天以前", "90 天以前", "180 天以前"],
                age,
                manager,
            ))
            .child(list)
            .into_element(),
    )
}

fn history_row(entry: &ProgressEntry, demo_mode: bool, manager: ListManager) -> AnyElement {
    let work = work_from_progress(entry);
    let resume = entry.clone();
    let open = entry.clone();
    let trial = crate::visual_preview::modern_shell();
    view()
        .p(px(12.0))
        .rounded(px(RADIUS_CARD))
        .bg(surface())
        .border_1()
        .border_color(if trial { line() } else { border() })
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .child(
            view()
                .w(px(if trial { 104.0 } else { 54.0 }))
                .flex_shrink_0()
                .child(if trial {
                    preview_art(&work, true)
                } else {
                    poster_thumb(&work, 54.0)
                }),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(4.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .child(
                            text(entry.title.clone())
                                .min_w(px(0.))
                                .flex_shrink(1.)
                                .truncate()
                                .text_size(px(14.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(text_color())
                                .number_of_lines(1),
                        )
                        .child(
                            text(if demo_mode {
                                "演示".to_owned()
                            } else {
                                entry.source_name.clone()
                            })
                            .text_size(px(10.0))
                            .text_color(faint())
                            .number_of_lines(1),
                        )
                        .child(if demo_mode {
                            chip("本机 · 演示".to_owned(), accent(), demo_tint())
                        } else {
                            match entry.synced {
                                Some(true) => chip("已同步".to_owned(), success(), success_tint()),
                                Some(false) => chip("仅本机".to_owned(), danger(), danger_tint()),
                                None => chip("本机".to_owned(), muted(), raised()),
                            }
                        }),
                )
                .child(
                    text(format!(
                        "{} · {} / {} · {}",
                        entry.episode_title,
                        format_time(entry.position),
                        if entry.duration > 0.0 {
                            format_time(entry.duration)
                        } else {
                            "--:--".to_owned()
                        },
                        relative_time(entry.updated_at)
                    ))
                    .text_size(px(11.0))
                    .text_color(muted())
                    .number_of_lines(1),
                )
                .children(
                    entry.wire["new_episodes"]
                        .as_u64()
                        .filter(|n| *n > 0)
                        .map(|n| chip(format!("更新 {n} 集"), accent(), raised())),
                )
                .children((entry.duration > 0.).then(|| progress_bar(entry.percent(), 3.0))),
        )
        .child(
            view()
                .flex_row()
                .gap(px(6.0))
                .child(button(
                    if entry.completed() {
                        "重播".to_owned()
                    } else {
                        "继续".to_owned()
                    },
                    Btn::Secondary,
                    move || state::resume_progress(&resume),
                ))
                .child(manager.choice(entry.key.clone(), entry.updated_at))
                .child(button("详情".to_owned(), Btn::Ghost, move || {
                    state::open_detail(work_from_progress(&open), Some(open.source.clone()))
                })),
        )
        .into_element()
}

fn relative_time(ms: u64) -> String {
    let now = nsh_core::time::unix_ms() as u64;
    let delta = now.saturating_sub(ms) / 1000;
    if delta < 90 {
        "刚刚".to_owned()
    } else if delta < 3600 {
        format!("{} 分钟前", delta / 60)
    } else if delta < 86400 {
        format!("{} 小时前", delta / 3600)
    } else if delta < 86400 * 30 {
        format!("{} 天前", delta / 86400)
    } else {
        format!("{} 个月前", delta / (86400 * 30))
    }
}

// ------------------------------- settings -------------------------------

pub fn settings_page() -> AnyElement {
    let active_tab = signal(0_usize);
    dynamic(move || settings_body(active_tab))
}

pub(super) fn settings_modal_dialog() -> AnyElement {
    on_key_with(
        "escape",
        nsh_core::element::KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        },
        |_| super::shell::close_settings_modal(),
    );
    let active_tab = signal(0_usize);
    let animate = crate::visual_preview::motion_enabled();
    let revealed = signal(!animate);
    if animate {
        set_timeout(std::time::Duration::from_millis(16), move || {
            revealed.set(true)
        });
    }
    nsh_core::element::modal()
        .role(AccessibilityRole::Dialog)
        .label("设置")
        .on_cancel(super::shell::close_settings_modal)
        .child(
            view()
                .size_full()
                .relative()
                .items_center()
                .justify_center()
                .p(px(24.0))
                .child(
                    view()
                        .absolute()
                        .inset_0()
                        .bg(alpha(0x000000, 0.56))
                        .opacity(move || if revealed.get() { 1.0_f32 } else { 0.0_f32 })
                        .transition_opacity()
                        .duration(|| {
                            if crate::visual_preview::motion_enabled() {
                                150.0_f32
                            } else {
                                0.0_f32
                            }
                        })
                        .ease_out()
                        .on_press(super::shell::close_settings_modal),
                )
                .child(
                    view()
                        .w_full()
                        .max_w(px(760.0))
                        .opacity(move || if revealed.get() { 1.0_f32 } else { 0.0_f32 })
                        .scale(move || if revealed.get() { 1.0_f32 } else { 0.96_f32 })
                        .transition_all()
                        .duration(|| {
                            if crate::visual_preview::motion_enabled() {
                                160.0_f32
                            } else {
                                0.0_f32
                            }
                        })
                        .ease_out()
                        .child(dynamic(move || settings_dialog_card(active_tab, true))),
                ),
        )
        .into_element()
}

fn settings_dialog_card(active_tab: Signal<usize>, is_modal: bool) -> AnyElement {
    let session = state::session();
    let library = state::library();
    let demo_mode = session.get().demo();
    let tab_now = active_tab.get();
    let nav_bg = rail_panel();
    let tabs: [(usize, &'static str); 5] = [
        (0, "实例与账号"),
        (1, "播放设置"),
        (2, "本机数据"),
        (4, "首页内容"),
        (3, "关于与快捷键"),
    ];
    let close_action = move || {
        if is_modal {
            super::shell::close_settings_modal();
        } else if !state::nav().get().stack.is_empty() {
            state::back();
        } else {
            state::go(Route::Home);
        }
    };
    view()
        .w_full()
        .max_w(px(760.0))
        .rounded(px(10.0))
        .overflow_hidden()
        .bg(if is_modal { bg() } else { surface() })
        .border_1()
        .border_color(border())
        .child(
            view()
                .h(px(46.0))
                .px(px(18.0))
                .flex_row()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_b_color(line())
                .child(
                    text("设置")
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(text_color()),
                )
                .child(
                    view()
                        .size(px(28.0))
                        .rounded(px(6.0))
                        .items_center()
                        .justify_center()
                        .focusable(true)
                        .focus_visible(keyboard_focus)
                        .role(AccessibilityRole::Button)
                        .label("关闭设置".to_owned())
                        .hover(|s| s.bg(hover()))
                        .on_press(close_action)
                        .child(icon(Icon::Close, 14.0, muted)),
                ),
        )
        .child(
            view()
                .flex_row()
                .h(px(440.0))
                .child(
                    view()
                        .w(px(142.0))
                        .flex_shrink_0()
                        .py(px(10.0))
                        .bg(nav_bg)
                        .border_r_1()
                        .border_r_color(line())
                        .gap(px(2.0))
                        .children(tabs.into_iter().map(|(idx, label)| {
                            let selected = tab_now == idx;
                            view()
                                .h(px(40.0))
                                .px(px(18.0))
                                .flex_row()
                                .items_center()
                                .bg(if selected {
                                    badge_fill()
                                } else {
                                    alpha(0x000000, 0.0)
                                })
                                .focusable(true)
                                .focus_visible(keyboard_focus)
                                .role(AccessibilityRole::Tab)
                                .label(label)
                                .accessibility_state(AccessibilityState {
                                    selected,
                                    ..Default::default()
                                })
                                .hover(move |s| if selected { s } else { s.bg(hover()) })
                                .on_press(move || active_tab.set(idx))
                                .child(
                                    text(label)
                                        .text_size(px(13.0))
                                        .font_weight(if selected {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if selected {
                                            rgb(0xffffff).into()
                                        } else {
                                            text_color()
                                        }),
                                )
                                .into_element()
                        })),
                )
                .child(
                    scroll().flex_1().child(
                        view()
                            .p(px(20.0))
                            .gap(px(14.0))
                            .child(match tab_now {
                                0 => connection_section(),
                                1 => playback_section(),
                                2 => view()
                                    .gap(px(12.0))
                                    .child(data_section())
                                    .child(channel_settings::panel())
                                    .child(settings_cloud::panel())
                                    .into_element(),
                                4 => home_shelves::preferences(),
                                _ => about_section(),
                            })
                            .children(demo_mode.then(|| {
                                view()
                                    .p(px(10.0))
                                    .rounded(px(8.0))
                                    .bg(demo_tint())
                                    .child(
                                        text("演示模式正在使用本机独立资料；“退出演示”不会删除片单与历史。".to_owned())
                                            .text_size(px(11.0))
                                            .text_color(accent()),
                                    )
                            })),
                    ),
                ),
        )
        .child(
            view()
                .h(px(48.0))
                .px(px(18.0))
                .flex_row()
                .items_center()
                .justify_between()
                .border_t_1()
                .border_t_color(line())
                .child(
                    text(format!(
                        "版本 {} · 资料 {} · 收藏 {} · 历史 {} · 共 {} 份资料",
                        env!("CARGO_PKG_VERSION"),
                        session.get().profile,
                        library.get().favorites.len(),
                        library.get().progress.len(),
                        state::profile_count()
                    ))
                    .text_size(px(11.0))
                    .text_color(faint())
                    .number_of_lines(1),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(button("完成", Btn::Primary, close_action)),
                ),
        )
        .into_element()
}

fn settings_body(active_tab: Signal<usize>) -> AnyElement {
    let session = state::session();
    let library = state::library();
    let demo_mode = session.get().demo();
    if crate::visual_preview::modern_shell() {
        return page_scroll(
            view()
                .w_full()
                .items_center()
                .py(px(8.0))
                .child(settings_dialog_card(active_tab, false))
                .into_element(),
        );
    }
    page_scroll(
        view()
            .gap(px(18.0))
            .child(page_head(
                "设置".to_owned(),
                "实例、播放与本地数据。密码只用于本次登录，不写入设置。".to_owned(),
                vec![],
            ))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(18.0))
                    .items_start()
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(420.0))
                            .gap(px(18.0))
                            .child(connection_section())
                            .child(playback_section()),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(420.0))
                            .gap(px(18.0))
                            .child(data_section())
                            .child(about_section()),
                    ),
            )
            .child(
                text(format!(
                    "当前资料 {} · 收藏 {} · 历史 {} · 本机共 {} 个资料",
                    session.get().profile,
                    library.get().favorites.len(),
                    library.get().progress.len(),
                    state::profile_count()
                ))
                .text_size(px(10.0))
                .text_color(faint()),
            )
            .children((demo_mode).then(|| {
                view().p(px(10.0)).rounded(px(8.0)).bg(demo_tint()).child(
                    text("演示模式正在使用本机独立资料；“退出演示”不会删除片单与历史。".to_owned())
                        .text_size(px(11.0))
                        .text_color(accent()),
                )
            }))
            .into_element(),
    )
}

fn panel(title: &'static str, subtitle: &'static str, body: impl IntoElement) -> AnyElement {
    view()
        .p(px(18.0))
        .rounded(px(RADIUS_CARD))
        .bg(surface())
        .border_1()
        .border_color(border())
        .gap(px(13.0))
        .child(
            view().gap(px(3.0)).child(h2(title)).child(
                text(subtitle)
                    .text_size(px(11.5))
                    .text_color(muted())
                    .line_height(nsh_core::LineHeight::Multiple(1.5)),
            ),
        )
        .child(body)
        .into_element()
}

pub fn inbox_page() -> AnyElement {
    let lifecycle = Owner::current();
    use crate::api::{self, Notification, NotificationAction};
    let items = signal(Vec::<Notification>::new());
    let busy = signal(false);
    let error = signal(String::new());
    let confirm_clear = signal(false);
    let load = move |action: Option<NotificationAction>| {
        let session = state::session().get_untracked();
        if busy.get_untracked() || !session.connected() {
            return;
        }
        busy.set(true);
        confirm_clear.set(false);
        error.set(String::new());
        lifecycle.run(|| {
            spawn(async move {
                let result = async {
                    if let Some(action) = action {
                        api::change_notification(&session.base, &session.token, action).await?;
                    }
                    api::notifications(&session.base, &session.token).await
                }
                .await;
                if state::session().get_untracked().generation != session.generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(value) => items.set(value),
                    Err(err) if err.is_auth() => state::session_expired(),
                    Err(err) => error.set(err.message()),
                }
            })
        });
    };
    load(None);
    page_scroll(
        view()
            .gap(px(12.0))
            .child(page_head(
                "站内通知",
                "当前账号的收藏更新、公告和系统消息",
                vec![
                    button("返回", Btn::Ghost, state::back),
                    button_enabled(
                        "刷新",
                        Btn::Secondary,
                        move || busy.get(),
                        move || load(None),
                    ),
                ],
            ))
            .child(dynamic(|| {
                button(
                    if crate::desktop_notifications::enabled() {
                        "Windows 通知已开启"
                    } else {
                        "开启 Windows 通知"
                    },
                    Btn::Secondary,
                    crate::desktop_notifications::toggle,
                )
            }))
            .child(text("运行期间接收更新，系统横幅只显示条数。").text_color(muted()))
            .child(dynamic(move || {
                let rows = items.get();
                let unread = rows.iter().filter(|n| !n.read).count();
                let status = if busy.get() {
                    "正在同步…".into()
                } else if !error.get().is_empty() {
                    error.get()
                } else if rows.is_empty() {
                    "暂无通知".into()
                } else {
                    format!("{} 条通知 · {unread} 条未读", rows.len())
                };
                let confirm = confirm_clear.get();
                view()
                    .gap(px(12.0))
                    .child(text(status).text_color(muted()))
                    .children((!rows.is_empty()).then(|| {
                        view()
                            .flex_row()
                            .gap(px(8.0))
                            .child(button_enabled(
                                if confirm {
                                    "确认清空所有通知"
                                } else {
                                    "清空通知"
                                },
                                Btn::Danger,
                                move || busy.get(),
                                move || {
                                    if confirm {
                                        load(Some(NotificationAction::Clear))
                                    } else {
                                        confirm_clear.set(true)
                                    }
                                },
                            ))
                            .children(confirm.then(|| {
                                button("取消", Btn::Ghost, move || confirm_clear.set(false))
                            }))
                    }))
                    .children(rows.into_iter().map(|item| {
                        let read_id = item.id.clone();
                        let destination = item.updated_work();
                        view()
                            .rounded(px(RADIUS_CARD))
                            .bg(surface())
                            .border_1()
                            .border_color(border())
                            .p(px(14.0))
                            .gap(px(7.0))
                            .child(
                                text(item.title)
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text_color()),
                            )
                            .child(
                                text(item.message)
                                    .text_size(px(13.0))
                                    .text_color(text_color()),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(text(relative_time(item.timestamp)).text_color(muted()))
                                    .children(destination.map(|work| {
                                        let note = item.id.clone();
                                        button("查看作品", Btn::Secondary, move || {
                                            if !item.read {
                                                let s = state::session().get_untracked();
                                                let id = note.clone();
                                                state::spawn_global(async move {
                                                    let result = crate::api::change_notification(
                                                        &s.base,
                                                        &s.token,
                                                        NotificationAction::Read(id),
                                                    )
                                                    .await;
                                                    if s.generation
                                                        == state::session()
                                                            .get_untracked()
                                                            .generation
                                                        && let Err(e) = result
                                                    {
                                                        state::toast(e.message(), ToastTone::Error);
                                                    }
                                                });
                                            }
                                            state::open_detail(work.clone(), None);
                                        })
                                    }))
                                    .children((!item.read).then(|| {
                                        button_enabled(
                                            "标为已读",
                                            Btn::Secondary,
                                            move || busy.get(),
                                            move || {
                                                load(Some(NotificationAction::Read(
                                                    read_id.clone(),
                                                )))
                                            },
                                        )
                                    }))
                                    .child(button_enabled(
                                        "删除",
                                        Btn::Ghost,
                                        move || busy.get(),
                                        move || {
                                            load(Some(NotificationAction::Delete(item.id.clone())))
                                        },
                                    )),
                            )
                            .into_element()
                    }))
                    .into_element()
            })),
    )
}

fn connection_section() -> AnyElement {
    let session = state::session();
    let demo_mode = session.get().demo();
    let connected = session.get().connected();
    let expired = session.get().expired;
    panel(
        "实例与账号",
        "连接现有 Linux / API 实例；不修改服务器，不写入凭据。",
        view()
            .gap(px(12.0))
            .child(
                view()
                    .p(px(11.0))
                    .rounded(px(8.0))
                    .bg(if demo_mode { demo_tint() } else { raised() })
                    .border_1()
                    .border_color(if demo_mode { accent_border(0.3) } else { border() })
                    .gap(px(4.0))
                    .child(
                        text(move || {
                            let state = session.get();
                            if state.demo() {
                                "演示模式：无需实例，数据仅在本机".to_string()
                            } else if state.expired {
                                "会话已过期：请重新登录".to_string()
                            } else if state.connected() {
                                format!("已连接 {} · {}", state.base.trim_end_matches('/'), state.account_label())
                            } else if state.base.is_empty() {
                                "尚未保存实例".to_string()
                            } else {
                                format!("已记住 {}；需要登录", state.base.trim_end_matches('/'))
                            }
                        })
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if demo_mode { accent() } else if expired { danger() } else { text_color() }
                        })
                        .number_of_lines(2),
                    )
                    .children((!demo_mode && !connected).then(connect_form)),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.0))
                    .children((!crate::visual_preview::official()).then(|| button(
                        if demo_mode { "退出演示".to_owned() } else { "进入演示模式".to_owned() },
                        Btn::Secondary,
                        move || {
                            if session.get().demo() {
                                state::leave_session();
                            } else {
                                state::enter_demo();
                            }
                        },
                    )))
                    .children((connected && crate::api::sync_supported() && crate::api_transport::token_metadata(&state::session().get_untracked().token).is_some_and(|v|matches!(v["role"].as_str(),Some("owner"|"admin")))).then(||button("实例管理",Btn::Secondary,||state::go(Route::Admin))))
                    .children((connected && crate::api::sync_supported()).then(|| button("账号安全与通知", Btn::Secondary, || state::go(Route::Account))))
                    .children((connected && session.get().server_downloads).then(|| button("实例下载",Btn::Secondary,||state::go(Route::Downloads))))
                    .children(connected.then(||button("观影室",Btn::Secondary,||state::go(Route::Rooms))))
                    .children((demo_mode || (connected && session.get().tv_mode)).then(||button(if crate::ui::shell::television_layout(){"关闭大屏模式"}else{"大屏模式"},Btn::Secondary,crate::ui::shell::toggle_television)))
                    .children(connected.then(||button("电视遥控与订阅",Btn::Secondary,||state::go(Route::Television))))
                    .children((connected && crate::api::sync_supported()).then(|| button("站内通知", Btn::Secondary, || state::go(Route::Inbox))))
                    .children((!demo_mode && (!session.get().base.is_empty() || connected)).then(|| {
                        button("断开连接".to_owned(), Btn::Ghost, state::leave_session)
                    })),
            )
            .children((!demo_mode && !connected).then(|| {
                text("实例地址保存在本机。Windows 加密保存会话，重启时尝试恢复；凭据过期后需重新登录。".to_owned())
                    .text_size(px(10.5))
                    .text_color(faint())
                    .line_height(nsh_core::LineHeight::Multiple(1.5))
            })),
    )
}

fn playback_section() -> AnyElement {
    let address = signal(String::new());
    let play = move || match state::play_address(&address.get_untracked()) {
        Ok(()) => address.set(String::new()),
        Err(e) => state::toast(e, ToastTone::Error),
    };
    let stored = state::settings();
    panel(
        "播放",
        "原生 NSH Video；F / F11 全屏，Esc 退出，空格与左右键在非输入焦点下控制。",
        view()
            .gap(px(12.0))
            .child(field("打开网络媒体",address,"HTTP(S) 播放地址，仅用于本次播放",false,|_|{},play))
            .child(button("播放此地址",Btn::Secondary,play))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        view()
                            .flex_1()
                            .gap(px(2.0))
                            .child(
                                text("自动播放下一集".to_owned())
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text_color()),
                            )
                            .child(
                                text("一集结束后 5 秒倒计时，可取消；只在当前会话触发一次".to_owned())
                                    .text_size(px(10.5))
                                    .text_color(muted())
                                    .number_of_lines(2),
                            ),
                    )
                    .child(dynamic(move || {
                        switch(stored.get().auto_next, move |on| {
                            state::update_settings(|settings| settings.auto_next = on);
                            state::toast(
                                if on { "已开启自动下一集" } else { "已关闭自动下一集" },
                                ToastTone::Info,
                            );
                        })
                    })),
            )
            .child(divider_line())
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(12.0))
                    .child(seconds_field(
                        "片头秒数",
                        stored.get().intro_seconds,
                        0,
                        "0 = 关闭；超过片长时忽略，片头区间内显示「跳过片头」",
                        move |value| state::update_settings(|settings| settings.intro_seconds = value),
                    ))
                    .child(seconds_field(
                        "片尾秒数",
                        stored.get().outro_seconds,
                        0,
                        "0 = 关闭；临近片尾显示「下一集」",
                        move |value| state::update_settings(|settings| settings.outro_seconds = value),
                    )),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        view()
                            .flex_1()
                            .gap(px(2.0))
                            .child(
                                text("自动跳过片头".to_owned())
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text_color()),
                            )
                            .child(
                                text("开启后进入片头区间直接 seek；关闭时保留手动按钮".to_owned())
                                    .text_size(px(10.5))
                                    .text_color(muted())
                                    .number_of_lines(2),
                            ),
                    )
                    .child(dynamic(move || {
                        switch(stored.get().auto_skip_intro, move |on| {
                            state::update_settings(|settings| settings.auto_skip_intro = on);
                            state::toast(
                                if on { "已开启自动跳过片头" } else { "已关闭自动跳过片头" },
                                ToastTone::Info,
                            );
                        })
                    })),
            )
            .child(divider_line())
            .child(
                view().flex_row().flex_wrap().gap(px(12.0))
                    .child(seconds_field("方向键跳转秒数", f64::from(stored.get().seek_seconds), 1,
                        "← / → 后退或前进", |value| state::update_settings(|s| s.seek_seconds = value as u32)))
                    .child(seconds_field("快速跳转秒数", f64::from(stored.get().fast_seek_seconds), 1,
                        "Shift + ← / → 后退或前进", |value| state::update_settings(|s| s.fast_seek_seconds = value as u32))),
            )
            .child(dynamic(|| {
                let s = state::settings().get();
                view().flex_row().flex_wrap().gap(px(8.0))
                    .child(button(if s.tmdb_backdrop_disabled {"作品背景图已关闭"}else{"作品背景图已开启"},Btn::Secondary,||state::update_settings(|s|s.tmdb_backdrop_disabled = !s.tmdb_backdrop_disabled)))
                    .child(button(format!("缓冲 · {}",s.buffer_strategy.label()),Btn::Secondary,||state::update_settings(|s|s.buffer_strategy=s.buffer_strategy.next())))
                    .child(button(if s.precache_next {"下集预读已开启"} else {"下集预读已关闭"},Btn::Secondary,||state::update_settings(|s|s.precache_next = !s.precache_next)))
                    .child(button(if s.disable_episode_names {"仅显示原集名"} else {"补全分集名"},Btn::Secondary,||state::update_settings(|s|s.disable_episode_names = !s.disable_episode_names)))
                    .child(button(if s.disable_thumbnail {"进度缩略图已关闭"} else {"显示进度缩略图"},Btn::Secondary,|| state::update_settings(|s|s.disable_thumbnail = !s.disable_thumbnail)))
                    .child(button(if s.disable_portrait {"短剧竖屏已关闭"} else {"允许短剧竖屏"},Btn::Secondary, || state::update_settings(|s|s.disable_portrait = !s.disable_portrait)))
                    .child(button(if s.comments.disable_auto {"弹幕手动匹配"} else {"进入播放自动匹配弹幕"},Btn::Secondary, || state::update_settings(|s|s.comments.disable_auto = !s.comments.disable_auto)))
                    .child(button(if s.comments.hide_heatmap {"弹幕分布已隐藏"} else {"显示弹幕分布"},Btn::Secondary, || state::update_settings(|s|s.comments.hide_heatmap = !s.comments.hide_heatmap)))
                    .into_element()
            }))
            .child(number_field("每集弹幕总量", f64::from(stored.get().comments.episode_limit), 0, u32::MAX, "0 为全量，超过上限时沿全片均匀取样", |n| state::update_settings(|s|s.comments.episode_limit=n as u32)))
            .child(episode_filter_editor())
            .child(
                view()
                    .gap(px(5.0))
                    .child(field_label("快捷键"))
                    .child(
                        text("Ctrl+K 搜索 · F 播放区全屏 · F11 主区全屏 · Esc 退出全屏 · Space 暂停 · ←/→ 跳转 · [ / ] 倍速".to_owned())
                            .text_size(px(11.0))
                            .text_color(muted())
                            .line_height(nsh_core::LineHeight::Multiple(1.6)),
                    )
                    .child(
                        text("输入框聚焦时，F、空格、方向键和 [ / ] 只编辑文字；这是原生焦点隔离。".to_owned())
                            .text_size(px(10.5))
                            .text_color(faint())
                            .line_height(nsh_core::LineHeight::Multiple(1.5)),
                    ),
            ),
    )
}

fn episode_filter_editor() -> AnyElement {
    let draft = signal(String::new());
    let add = move |regex| {
        let mut f = state::settings().get_untracked().episode_filter;
        match f.add(&draft.get_untracked(), regex) {
            Ok(()) => {
                state::update_settings(|s| s.episode_filter = f);
                draft.set(String::new());
            }
            Err(message) => state::toast(message, ToastTone::Error),
        }
    };
    view()
        .gap(px(8.0))
        .child(field(
            "剧集标题过滤",
            draft,
            "例如：预告、花絮，或输入正则表达式",
            false,
            |_| {},
            move || add(false),
        ))
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .child(button("添加关键词", Btn::Secondary, move || {
                    add(false)
                }))
                .child(button("添加正则", Btn::Secondary, move || add(true))),
        )
        .child(dynamic(|| {
            let f = state::settings().get().episode_filter;
            view()
                .gap(px(6.0))
                .child(button(
                    if f.include_only {
                        "仅显示匹配集"
                    } else {
                        "隐藏匹配集"
                    },
                    Btn::Secondary,
                    || {
                        state::update_settings(|s| {
                            s.episode_filter.include_only = !s.episode_filter.include_only
                        });
                    },
                ))
                .children(f.rules.into_iter().enumerate().map(|(i, r)| {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            text(r.pattern)
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_color(text_color()),
                        )
                        .child(button(
                            if r.enabled { "已启用" } else { "已停用" },
                            Btn::Secondary,
                            move || {
                                state::update_settings(|s| {
                                    if let Some(rule) = s.episode_filter.rules.get_mut(i) {
                                        rule.enabled = !rule.enabled;
                                    }
                                })
                            },
                        ))
                        .child(button("删除规则", Btn::Secondary, move || {
                            state::update_settings(|s| {
                                if i < s.episode_filter.rules.len() {
                                    s.episode_filter.rules.remove(i);
                                }
                            })
                        }))
                }))
                .into_element()
        }))
        .into_element()
}

fn seconds_field(
    label: &'static str,
    initial: f64,
    minimum: u32,
    hint: &'static str,
    set: impl Fn(f64) + 'static,
) -> AnyElement {
    number_field(label, initial, minimum, 3600, hint, set)
}
fn number_field(
    label: &'static str,
    initial: f64,
    minimum: u32,
    maximum: u32,
    hint: &'static str,
    set: impl Fn(f64) + 'static,
) -> AnyElement {
    let draft = signal(format!("{:.0}", initial.max(0.0)));
    let set = std::rc::Rc::new(set);
    let commit = {
        let set = set.clone();
        std::rc::Rc::new(move || {
            let value = draft
                .get()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .unwrap_or(initial)
                .round()
                .clamp(f64::from(minimum), f64::from(maximum));
            set(value);
            draft.set(format!("{value:.0}"));
        })
    };
    view()
        .flex_1()
        .min_w(px(180.0))
        .gap(px(5.0))
        .child(field_label(label))
        .child(
            input()
                .value(move || draft.get())
                .placeholder("0")
                .placeholder_color(|| color(faint()))
                .text_color(text_color())
                .text_size(px(13.0))
                .h(px(36.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .bg(raised())
                .border_1()
                .border_color(border())
                .focus(|s| s.border_color(accent_border(0.65)))
                .auto_correct(false)
                .on_change(move |next: &str| draft.set(next.to_string()))
                .on_submit({
                    let commit = commit.clone();
                    move |_: &str| commit()
                })
                .on_blur({
                    let commit = commit.clone();
                    move |_: &()| commit()
                }),
        )
        .child(
            text(hint)
                .text_size(px(10.0))
                .text_color(faint())
                .line_height(nsh_core::LineHeight::Multiple(1.4)),
        )
        .into_element()
}

fn data_section() -> AnyElement {
    let special = signal(state::special_sources_enabled());
    let library = state::library();
    let stored = state::settings();
    let clear = signal(0u8);
    let recommendations = signal(home_shelves::cache_usage());
    let cache = signal(state::detail_cache_usage());
    panel(
        "本机数据",
        "收藏、历史与进度按实例和账号分资料保存；演示资料单独一份。",
        view()
            .gap(px(11.0))
            .child(button("本机下载与离线播放",Btn::Secondary,||state::go(Route::Offline)))
            .child(dynamic(move || {
                let enabled=special.get();
                view().flex_row().flex_wrap().gap(px(8.))
                  .child(button(if enabled {"关闭本机特殊源入口"}else{"开启本机特殊源入口"},Btn::Secondary,move ||{
                    state::enable_special_sources(!enabled);special.set(!enabled);
                  }))
                  .children((enabled && state::session().get().connected()).then(||button("进入特殊源专区",Btn::Secondary,||state::open_sources_scoped(true)))).into_element()
            }))
            .child(view().flex_row().items_center().gap(px(8.)).child(text(move||{
                let (n,bytes)=recommendations.get();
                format!("首页推荐 · {n} 条 · {:.1} KiB 文本", bytes as f64/1024.)
            }).text_color(muted())).child(button("清理推荐缓存",Btn::Secondary,move||{home_shelves::clear_cache();recommendations.set(home_shelves::cache_usage());})))
            .child(view().flex_row().items_center().gap(px(8.)).child(text(move || {
                let (count,bytes)=cache.get();
                format!("详情缓存 · {count} 部 · {:.1} KiB 文本",bytes as f64/1024.)
            }).text_color(muted()))
                .child(button("清理详情缓存", Btn::Secondary, move || {state::clear_detail_cache(); cache.set(state::detail_cache_usage());})))
            .child(
                view()
                    .flex_row()
                    .gap(px(9.0))
                    .child(stat_card("收藏", move || state::library().get().favorites.len().to_string()))
                    .child(stat_card("历史", move || state::library().get().progress.len().to_string()))
                    .child(stat_card("自动下一集", move || if stored.get().auto_next { "开".to_owned() } else { "关".to_owned() })),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(button("清除本机历史", Btn::Ghost, move ||clear.set(1)))
                    .child(button("清除本机片单和播放记忆", Btn::Danger,move ||clear.set(2))),
            )
            .child(dynamic(move ||{
                let mode=clear.get();if mode==0{return view().into_element();}
                let lib=library.get();let msg=if mode==1{format!("清除本资料的 {} 条本机观看记录？",lib.progress.len())}else{
                    format!("清除本资料的 {} 项收藏、{} 条历史、{} 项片源记忆和 {} 项片头片尾设置？",lib.favorites.len(),lib.progress.len(),lib.last_sources.len(),lib.work_skips.len())
                };
                view().gap(px(6.0)).child(text(msg).text_color(text_color())).child(view().flex_row().gap(px(6.0)).child(button("确认清除本机记录",Btn::Danger,move ||{
                    clear.set(0);if mode==1{state::clear_history()}else{state::clear_all_local()}
                })).child(button("取消",Btn::Ghost,move ||clear.set(0)))).into_element()
            }))
            .child(
                text("收藏与观看记录在已连接实例且存储类型支持同步时写入服务端；失败的行标记“仅本机”，不会冒充云同步。连不上的记录仍留在本机，重登后按时间合并。".to_owned())
                    .text_size(px(10.5))
                    .text_color(faint())
                    .line_height(nsh_core::LineHeight::Multiple(1.55)),
            ),
    )
}

fn stat_card(label: &'static str, value: impl Fn() -> String + 'static) -> AnyElement {
    view()
        .flex_1()
        .min_w(px(90.0))
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(raised())
        .border_1()
        .border_color(border())
        .gap(px(2.0))
        .child(
            text(value)
                .text_size(px(20.0))
                .font_weight(FontWeight::BOLD)
                .text_color(text_color()),
        )
        .child(text(label).text_size(px(10.0)).text_color(muted()))
        .into_element()
}

fn about_section() -> AnyElement {
    panel(
        "关于",
        "MoonTVPlus 桌面客户端",
        view()
            .gap(px(9.0))
            .child(info_row("版本", env!("CARGO_PKG_VERSION")))
            .child(info_row("平台", "Windows · NSH"))
            .child(info_row("播放器", "Media Foundation · Direct2D"))
            .children(crate::visual_preview::official().then(update_controls)),
    )
}

fn update_controls() -> AnyElement {
    let busy = signal(false);
    let status = signal(String::new());
    let version = signal(None::<String>);
    view()
        .gap(px(8.0))
        .child(button("Windows 下载页", Btn::Secondary, || {
            spawn(async {
                let _ = nsh_core::element::open_url(crate::update::DOWNLOADS).await;
            });
        }))
        .children(crate::update::configured().then(|| {
            button_enabled(
                "检查更新",
                Btn::Secondary,
                move || busy.get(),
                move || {
                    busy.set(true);
                    version.set(None);
                    status.set("正在验证更新清单…".into());
                    spawn(async move {
                        let (tx, rx) = tokio::sync::oneshot::channel();
                        std::thread::spawn(move || {
                            let _ = tx.send(crate::update::check());
                        });
                        let outcome = rx.await;
                        busy.set(false);
                        match outcome {
                            Ok(Ok(Some(asset))) => {
                                status.set(format!("可安装 {}", asset.version));
                                version.set(Some(asset.version));
                            }
                            Ok(Ok(None)) => status.set("当前已是最新版本".into()),
                            Ok(Err(error)) => status.set(format!("无法检查更新：{error}")),
                            Err(_) => status.set("无法检查更新，请稍后重试".into()),
                        }
                    });
                },
            )
        }))
        .child(dynamic(move || {
            let Some(next) = version.get() else {
                return view().into_element();
            };
            button_enabled(
                "安装新版到独立目录",
                Btn::Primary,
                move || busy.get(),
                move || {
                    busy.set(true);
                    status.set("正在下载并验证新版…".into());
                    let next = next.clone();
                    spawn(async move {
                        let (tx, rx) = tokio::sync::oneshot::channel();
                        std::thread::spawn(move || {
                            let _ = tx.send(crate::update::install(&next));
                        });
                        let outcome = rx.await;
                        busy.set(false);
                        match outcome {
                            Ok(Ok(path)) => {
                                version.set(None);
                                status.set(format!(
                                    "新版已安装到 {}。请关闭当前窗口，再打开新版。",
                                    path.display()
                                ));
                                let _ =
                                    std::process::Command::new("explorer.exe").arg(path).spawn();
                            }
                            Ok(Err(error)) => {
                                status.set(format!("安装失败，当前版本仍可使用：{error}"))
                            }
                            Err(_) => status.set("安装未完成，当前版本仍可使用".into()),
                        }
                    });
                },
            )
        }))
        .child(text(move || status.get()).text_color(muted()))
        .into_element()
}

fn info_row(label: &'static str, value: &'static str) -> AnyElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(text(label).text_size(px(11.5)).text_color(muted()))
        .child(
            text(value)
                .text_size(px(11.5))
                .text_color(text_color())
                .number_of_lines(2),
        )
        .into_element()
}

pub(crate) fn install_source_probes() {
    speed_controls::install();
}
