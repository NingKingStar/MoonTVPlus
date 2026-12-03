//! The app shell: navigation column, search bar and content switch.

use nsh_core::{
    desktop::{
        TitleBarOptions, TitleBarStyle, WindowAttributes, WindowFrameStyle, WindowMode,
        WindowPlacement,
    },
    element::{KeyOptions, desktop::current_window, input},
    geometry::{Bounds, Point, Points, Size},
    keymap::When,
    prelude::*,
    storage::Storage,
};

use crate::{
    state::{self, LoadPhase, Route},
    ui::{
        appearance::AppearanceMenu,
        icons::{Icon, icon},
        pages,
        player::PlayerPage,
        theme::*,
        widgets::{Btn, button, demo_chip, toast_overlay},
    },
};

const WINDOW_PLACEMENT_KEY: &str = "moontv.nsh.window.v1";

fn load_window_placement() -> WindowPlacement {
    if let Some(saved) = Storage::get_item(WINDOW_PLACEMENT_KEY)
        .and_then(|json| serde_json::from_str::<WindowPlacement>(&json).ok())
        .filter(|placement| {
            placement.bounds.size.width.0 >= 1100.0 && placement.bounds.size.height.0 >= 700.0
        })
    {
        let mut placement = saved;
        if placement.mode == WindowMode::FullScreen {
            placement.mode = WindowMode::Normal;
        }
        return placement;
    }
    let displays = nsh_core::element::desktop::displays();
    let Some(display) = displays
        .iter()
        .find(|display| display.primary)
        .or_else(|| displays.first())
    else {
        return WindowPlacement::new(
            WindowMode::Normal,
            Bounds::new(
                Point::new(Points(0.0), Points(0.0)),
                Size::new(Points(1440.0), Points(900.0)),
            ),
        );
    };
    let area = display.visible_bounds;
    let width = (area.size.width.0 * 0.8).max(1100.0).min(area.size.width.0);
    let height = (area.size.height.0 * 0.8)
        .max(700.0)
        .min(area.size.height.0);
    let x = area.origin.x.0 + (area.size.width.0 - width) / 2.0;
    let y = area.origin.y.0 + (area.size.height.0 - height) / 2.0;
    WindowPlacement::new(
        WindowMode::Normal,
        Bounds::new(
            Point::new(Points(x), Points(y)),
            Size::new(Points(width), Points(height)),
        ),
    )
}

#[derive(Clone, Default, PartialEq)]
pub struct MiniPlayer(pub Option<WindowPlacement>);
pub fn mini_active() -> bool {
    global::<MiniPlayer>().get().0.is_some()
}
pub fn toggle_mini() {
    let window = current_window();
    let previous = global::<MiniPlayer>().get_untracked();
    let mut attr = WindowAttributes::default();
    if let Some(placement) = previous.0 {
        attr.min_size = Some(Some(Size::new(Points(1100.0), Points(700.0))));
        attr.level = Some(nsh_core::desktop::WindowLevel::Normal);
        window.set(attr);
        window.set_placement(placement);
        global::<MiniPlayer>().set(MiniPlayer(None));
        return;
    }
    let Some(w) = window.state() else {
        return;
    };
    if w.mode == WindowMode::FullScreen || state::route() != Route::Player {
        return;
    }
    global::<MiniPlayer>().set(MiniPlayer(Some(w.placement)));
    state::player().update(|p| p.panel_open = false);
    let area = w
        .display
        .and_then(nsh_core::element::desktop::display)
        .map(|d| d.visible_bounds)
        .unwrap_or(w.bounds);
    let width = area.size.width.0.min(480.0);
    let height = width * 9.0 / 16.0;
    attr.min_size = Some(Some(Size::new(Points(256.0), Points(144.0))));
    attr.level = Some(nsh_core::desktop::WindowLevel::Floating);
    window.set(attr);
    window.set_placement(WindowPlacement::new(
        WindowMode::Normal,
        Bounds::new(
            Point::new(
                Points(area.origin.x.0 + (area.size.width.0 - width - 16.0).max(0.0)),
                Points(area.origin.y.0 + (area.size.height.0 - height - 16.0).max(0.0)),
            ),
            Size::new(Points(width), Points(height)),
        ),
    ));
}

#[derive(Clone, Default, PartialEq)]
struct SettingsModalOpen(bool);

pub fn open_settings_modal() {
    global::<SettingsModalOpen>().set(SettingsModalOpen(true));
}

pub fn close_settings_modal() {
    global::<SettingsModalOpen>().set(SettingsModalOpen(false));
}

#[derive(Clone, Default, PartialEq)]
struct HomeScrolled(bool);

pub fn set_home_scrolled(scrolled: bool) {
    if global::<HomeScrolled>().get_untracked().0 != scrolled {
        global::<HomeScrolled>().set(HomeScrolled(scrolled));
    }
}

pub fn home_scrolled() -> bool {
    global::<HomeScrolled>().get().0
}

pub fn home_hero_overlay() -> bool {
    crate::visual_preview::modern_shell()
        && !television_layout()
        && state::route() == Route::Home
        && !home_scrolled()
}

#[derive(Clone, Default, PartialEq)]
struct TVLayout(Option<u64>);
pub(super) fn television_layout() -> bool {
    let owner = state::session().get();
    (owner.demo() || (owner.connected() && owner.tv_mode))
        && global::<TVLayout>().get().0 == Some(owner.generation)
}
pub(super) fn toggle_television() {
    let active = television_layout();
    let s = state::session().get_untracked();
    if !active && !(s.demo() || (s.connected() && s.tv_mode)) {
        return;
    }
    global::<TVLayout>().set(TVLayout((!active).then_some(s.generation)));
    if !active {
        state::home();
    } else {
        pages::television::stop_receiver();
    }
}
fn television_navigation() -> AnyElement {
    use super::widgets::{Btn, button};
    let current = state::route();
    view()
        .flex_row()
        .flex_wrap()
        .gap(px(10.0))
        .px(px(24.0))
        .py(px(8.0))
        .bg(sidebar())
        .child(button("返回", Btn::Ghost, state::back))
        .children(
            [
                ("首页", Route::Home),
                ("片库", Route::Discover),
                ("搜索", Route::Search),
                ("收藏", Route::Favorites),
                ("历史", Route::History),
                ("个人中心", Route::Settings),
            ]
            .into_iter()
            .map(|(label, route)| {
                button(
                    label,
                    if route == current {
                        Btn::Primary
                    } else {
                        Btn::Secondary
                    },
                    move || match route {
                        Route::Discover => state::open_discover(),
                        Route::Search => state::open_search(),
                        Route::Home => state::home(),
                        _ => state::go(route.clone()),
                    },
                )
            }),
        )
        .child(pages::television::receiver_badge())
        .child(button("退出大屏", Btn::Ghost, toggle_television))
        .into_element()
}

#[component]
pub fn Shell() -> impl IntoElement {
    super::site_art::install();
    pages::room_page::install();
    pages::television::install_receiver();
    pages::settings_cloud::install();
    crate::desktop_notifications::install();
    let search_ref = element_ref();
    let appearance = crate::visual_preview::modern_shell().then(AppearanceMenu::new);
    #[cfg(moontv_trial_media)]
    effect(move || {
        nsh_platform_windows::set_directional_navigation(
            television_layout()
                && (state::route() != Route::Player || super::player::remote_menu_visible())
                && !state::search_state().get().panel_open
                && !appearance.is_some_and(|m| m.is_open()),
        )
    });
    let trial = crate::visual_preview::modern_shell();
    let window = current_window();
    effect({
        let window = window.clone();
        move || {
            let mut title_bar = TitleBarOptions::default();
            title_bar.style = TitleBarStyle::Hidden;
            title_bar.height = Some(Points(if trial { 54.0 } else { 40.0 }));
            let mut attributes = WindowAttributes::default();
            attributes.title_bar = Some(title_bar);
            attributes.min_size = Some(Some(Size::new(Points(1100.0), Points(700.0))));
            window.set(attributes);
            window.set_placement(load_window_placement());
            crate::logbook::event(
                "window_chrome",
                serde_json::json!({"style": "hidden", "height": if trial { 54 } else { 40 }}),
            );
        }
    });
    effect(|| {
        if state::route() != Route::Player && mini_active() {
            toggle_mini();
        }
    });
    let player_fullscreen = computed(|| state::player().get().fullscreen);
    effect(move || {
        let _ = state::route();
        let _ = television_layout();
        close_settings_modal();
    });
    let titlebar_visible = computed(move || {
        if trial {
            false
        } else {
            state::route() != Route::Player
                || (!mini_active()
                    && !state::player().get().fullscreen
                    && state::player_top_chrome().get().0)
        }
    });
    effect({
        let window = window.clone();
        move || {
            let hidden = state::route() == Route::Player
                && (mini_active()
                    || !state::player_top_chrome().get().0
                    || player_fullscreen.get());
            let player_mode = state::route() == Route::Player;
            let mut title_bar = TitleBarOptions::default();
            title_bar.style = TitleBarStyle::Hidden;
            title_bar.height = Some(Points(if hidden {
                0.1
            } else if trial && !player_mode {
                54.0
            } else {
                40.0
            }));
            let mut attributes = WindowAttributes::default();
            attributes.title_bar = Some(title_bar);
            attributes.frame = Some(if player_mode {
                WindowFrameStyle::None
            } else {
                WindowFrameStyle::Default
            });
            window.set(attributes);
        }
    });
    effect({
        let window = window.clone();
        move || {
            let Some(state) = window.state() else {
                return;
            };
            if !mini_active()
                && state.placement.bounds.size.width.0 >= 1100.0
                && state.placement.bounds.size.height.0 >= 700.0
                && let Ok(json) = serde_json::to_string(&state.placement)
            {
                let _ = Storage::set_item(WINDOW_PLACEMENT_KEY, json);
            }
        }
    });
    on_key_with(
        "ctrl+k",
        KeyOptions {
            when: When::NotEditing,
            ..Default::default()
        },
        move |_| {
            if let Some(menu) = appearance {
                menu.close(false);
            }
            if state::route() == Route::Player {
                if mini_active() {
                    toggle_mini();
                }
                state::save_progress(true);
            }
            if state::guest_login().get_untracked().open {
                return;
            }
            state::open_search_panel();
            set_timeout(std::time::Duration::from_millis(120), move || {
                search_ref.focus()
            });
        },
    );
    view()
        .flex_1()
        .flex_col()
        .relative()
        .child(dynamic(move || {
            if titlebar_visible.get() {
                shell_titlebar(appearance)
            } else {
                view().h(px(0.0)).into_element()
            }
        }))
        .child(dynamic(move || {
            view()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .child(if state::route() == Route::Player {
                    view()
                        .flex_1()
                        .bg(STAGE)
                        .child(PlayerPage::element(()))
                        .into_element()
                } else {
                    let hide_sidebar =
                        television_layout() || (trial && state::route() == Route::Discover);
                    let overlay_home_topbar =
                        trial && !television_layout() && state::route() == Route::Home;
                    let page_host = view().flex_1().min_h(px(0.0)).child(dynamic(move || {
                        match state::route() {
                            Route::Connect => pages::connect_page(),
                            Route::Home => pages::home_page(),
                            Route::Following => pages::catalog_pages::following(),
                            Route::Channel(kind) => pages::catalog_pages::channel(kind),
                            Route::Discover => pages::discover_page(),
                            Route::Editorial => pages::editorial::page(),
                            Route::Sources => pages::source_browse_page(),
                            Route::Duanju => pages::duanju_page(),
                            Route::Search => pages::search_page(),
                            Route::Detail(_) => pages::detail_page(),
                            Route::WorkInfo(title, year) => pages::work_info::page(title, year),
                            Route::Favorites => pages::favorites_page(),
                            Route::History => pages::history_page(),
                            Route::ScanLogin(base, telegram) => {
                                pages::account_page::scan_login(base, telegram)
                            }
                            Route::Register(base) => pages::account_page::registration(base),
                            Route::Account => pages::account_page::page(),
                            Route::Admin => pages::admin_page::page(),
                            Route::AdminDevices(name) => pages::account_page::managed_devices(name),
                            Route::AdminCatalog => pages::admin_catalog_page::page(),
                            Route::Rooms => pages::room_page::page(),
                            Route::Television => pages::television::page(),
                            Route::AdminScripts => pages::admin_scripts_page::page(),
                            Route::AdminDocument => pages::admin_document_page::page(),
                            Route::AdminSettings => pages::admin_settings::page(),
                            Route::AdminAccess(name) => pages::admin_access_page::page(name),
                            Route::Station(s, c) => pages::live_page::page(Some((s, c))),
                            Route::Live => pages::live_page::page(None),
                            Route::Offline => pages::offline_page::page(),
                            Route::Downloads => pages::server_download_page::page(),
                            Route::Inbox => pages::inbox_page(),
                            Route::Chat(context) => pages::chat_page::page(context),
                            Route::Settings => pages::settings_page(),
                            Route::Player => PlayerPage::element(()).into_element(),
                        }
                    }));
                    if trial && !television_layout() {
                        if overlay_home_topbar {
                            return view()
                                .flex_1()
                                .min_h(px(0.0))
                                .overflow_hidden()
                                .relative()
                                .bg(bg())
                                .child(page_host)
                                .child(
                                    view()
                                        .absolute()
                                        .top(px(topbar_height()))
                                        .left_0()
                                        .bottom_0()
                                        .z_index(40)
                                        .child(dynamic(navigation_sidebar)),
                                )
                                .child(
                                    view()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .right_0()
                                        .z_index(45)
                                        .child(dynamic(move || topbar(search_ref, appearance))),
                                )
                                .into_element();
                        }
                        return view()
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_hidden()
                            .flex_col()
                            .bg(bg())
                            .child(topbar(search_ref, appearance))
                            .child(
                                view()
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .overflow_hidden()
                                    .flex_row()
                                    .children((!hide_sidebar).then(navigation_sidebar))
                                    .child(page_host),
                            )
                            .into_element();
                    }
                    let main_col = view()
                        .flex_1()
                        .min_w(px(0.0))
                        .children(television_layout().then(television_navigation))
                        .child(topbar(search_ref, appearance))
                        .child(page_host);
                    view()
                        .flex_1()
                        .flex_row()
                        .bg(|| {
                            if crate::visual_preview::styled() {
                                preview_bg()
                            } else {
                                bg()
                            }
                        })
                        .children((!hide_sidebar).then(navigation_sidebar))
                        .child(main_col)
                        .into_element()
                })
                .into_element()
        }))
        .child(toast_overlay())
        .child(search_backdrop())
        .child(search_panel_overlay())
        .children(appearance.map(AppearanceMenu::overlay))
        .child(when(
            || global::<SettingsModalOpen>().get().0,
            pages::settings_modal_dialog,
        ))
        .child(when(
            || state::guest_login().get().open,
            pages::guest_login_dialog,
        ))
        .into_element()
}

fn shell_titlebar(appearance: Option<AppearanceMenu>) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    view()
        .w_full()
        .h(px(40.0))
        .px(px(14.0))
        .flex_row()
        .items_center()
        .gap(px(9.0))
        .bg(if trial {
            sidebar()
        } else {
            rgb(0x0c0f14).into()
        })
        .border_b_1()
        .border_b_color(if trial { sidebar_border() } else { line() })
        .overflow_hidden()
        .window_drag(true)
        .child(
            view()
                .size(px(22.0))
                .rounded(px(6.0))
                .bg_linear_to_br()
                .gradient_from(if trial { badge_fill() } else { accent() })
                .gradient_to(accent())
                .items_center()
                .justify_center()
                .child(
                    text("M")
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if trial {
                            rgb(0xffffff).into()
                        } else {
                            on_accent()
                        }),
                ),
        )
        .child(
            text("MoonTVPlus")
                .text_size(px(13.5))
                .font_weight(FontWeight::BOLD)
                .text_color(text_color()),
        )
        .child(view().flex_1())
        .children(appearance.map(|menu| {
            if state::route() == Route::Player {
                menu.player_toggle()
            } else {
                menu.trigger()
            }
        }))
        // NSH's hidden title bar draws its three system controls in this
        // right edge (46pt each). Keep our title/logo clear of them.
        .child(
            view()
                .w(px(if appearance.is_some() { 129.0 } else { 138.0 }))
                .flex_shrink_0(),
        )
        .into_element()
}

fn nav_divider() -> AnyElement {
    view()
        .h(px(1.0))
        .mx(px(10.0))
        .my(px(7.0))
        .bg(move || {
            if home_hero_overlay() {
                alpha(0xffffff, 0.14)
            } else {
                line()
            }
        })
        .into_element()
}

fn navigation_sidebar() -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    if trial {
        let hero_scrim_h = if window().width.0 < 1180.0 {
            420.0 - topbar_height()
        } else {
            470.0 - topbar_height()
        };
        let base = view()
            .w(px(sidebar_width()))
            .h_full()
            .relative()
            .flex_col()
            .transition_colors()
            .duration(|| {
                if crate::visual_preview::motion_enabled() {
                    180.0_f32
                } else {
                    0.0_f32
                }
            })
            .ease_out()
            .style_when(home_hero_overlay, |s| s.bg(alpha(0x000000, 0.0)))
            .style_when(
                || !home_hero_overlay(),
                |s| {
                    s.bg(sidebar())
                        .border_r_1()
                        .border_r_color(sidebar_border())
                },
            )
            .child(when(home_hero_overlay, move || {
                view()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(hero_scrim_h))
                    .bg_linear_to_r()
                    .gradient_from(alpha(0x101012, 0.84))
                    .gradient_via(alpha(0x101012, 0.48))
                    .gradient_to(alpha(0x101012, 0.0))
                    .pointer_events(PointerEvents::None)
            }));
        return base
            .child(
                scroll().flex_1().child(
                    view()
                        .px(px(10.0))
                        .pt(px(8.0))
                        .pb(px(14.0))
                        .gap(px(2.0))
                        .child(nav_row("home", "首页", Icon::Home))
                        .child(nav_row("following", "你正在追", Icon::Play))
                        .child(dynamic(|| {
                            let catalog = pages::catalog_pages::directory();
                            view()
                                .gap(px(2.))
                                .children(
                                    [
                                        ("tv", "电视剧"),
                                        ("movie", "电影"),
                                        ("show", "综艺"),
                                        ("anime", "动漫"),
                                    ]
                                    .into_iter()
                                    .filter(|(key, _)| {
                                        catalog.entries.iter().any(|r| r.kind.key() == *key)
                                    })
                                    .map(|(key, label)| nav_row(key, label, Icon::Film)),
                                )
                                .children(
                                    (catalog.shorts || state::session().get().demo())
                                        .then(|| nav_row("duanju", "短剧", Icon::Film)),
                                )
                                .into_element()
                        }))
                        .child(nav_divider())
                        .child(nav_row("discover", "片库筛选", Icon::Grid))
                        .child(nav_row("sources", "单源浏览", Icon::Server))
                        .child(nav_row("live", "电视直播", Icon::Film))
                        .child(nav_divider())
                        .child(nav_row("history", "观看历史", Icon::History))
                        .child(nav_row("favorites", "我的收藏", Icon::Bookmark))
                        .child(nav_row("settings", "设置", Icon::Settings)),
                ),
            )
            .into_element();
    }
    view()
        .w(px(sidebar_width()))
        .h_full()
        .bg(|| {
            if crate::visual_preview::styled() {
                preview_sidebar()
            } else {
                sidebar()
            }
        })
        .border_r_1()
        .border_r_color(line())
        .flex_col()
        .children((!crate::visual_preview::modern_shell()).then(brand))
        .child(
            view()
                .px(px(14.0))
                .pt(px(14.0))
                .gap(px(3.0))
                .child(
                    text("浏览".to_owned())
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(faint())
                        .letter_spacing(px(1.2))
                        .px(px(10.0))
                        .pb(px(6.0)),
                )
                .child(nav_row("home", "首页", Icon::Home))
                .child(nav_row("discover", "发现", Icon::Grid))
                .child(nav_row("sources", "单源", Icon::Server))
                .child(nav_row("duanju", "短剧", Icon::Film))
                .child(nav_row("live", "电视直播", Icon::Film)),
        )
        .child(
            view()
                .px(px(14.0))
                .pt(px(18.0))
                .gap(px(3.0))
                .child(
                    text("我的".to_owned())
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(faint())
                        .letter_spacing(px(1.2))
                        .px(px(10.0))
                        .pb(px(6.0)),
                )
                .child(nav_row("favorites", "收藏", Icon::Bookmark))
                .child(nav_row("history", "历史", Icon::History)),
        )
        .child(
            view()
                .px(px(14.0))
                .pt(px(18.0))
                .gap(px(3.0))
                .child(
                    text("系统".to_owned())
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(faint())
                        .letter_spacing(px(1.2))
                        .px(px(10.0))
                        .pb(px(6.0)),
                )
                .child(nav_row("settings", "设置", Icon::Settings)),
        )
        .child(view().flex_1())
        .child(session_card())
        .into_element()
}

fn brand() -> AnyElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .px(px(18.0))
        .pt(px(22.0))
        .pb(px(22.0))
        .child(
            view()
                .size(px(34.0))
                .rounded(px(10.0))
                .bg_linear_to_br()
                .gradient_from(if crate::visual_preview::modern_shell() {
                    text_color()
                } else {
                    rgb(0xf0c583).into()
                })
                .gradient_to(if crate::visual_preview::modern_shell() {
                    text_color()
                } else {
                    rgb(0xb77b35).into()
                })
                .items_center()
                .justify_center()
                .child(icon(Icon::Film, 19.0, || {
                    if crate::visual_preview::modern_shell() {
                        sidebar()
                    } else {
                        rgb(0x1b1307).into()
                    }
                })),
        )
        .child(
            view()
                .gap(px(1.0))
                .child(
                    text("MoonTVPlus")
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(text_color())
                        .letter_spacing(px(0.2)),
                )
                .children((!crate::visual_preview::enabled()).then(|| {
                    text(format!("NSH 原生 · {}", env!("CARGO_PKG_VERSION")))
                        .text_size(px(10.5))
                        .text_color(faint())
                        .letter_spacing(px(0.4))
                })),
        )
        .into_element()
}

fn nav_row(key: &'static str, label: &'static str, icon_name: Icon) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    let active = move || state::route().nav_key() == Some(key);
    let accent = move || {
        if trial {
            crate::ui::theme::accent()
        } else if crate::visual_preview::styled() {
            preview_accent()
        } else {
            crate::ui::theme::accent()
        }
    };
    view()
        .h(px(if trial { 36.0 } else { 38.0 }))
        .px(px(10.0))
        .rounded(px(if trial { 6.0 } else { 9.0 }))
        .flex_row()
        .relative()
        .items_center()
        .gap(px(if trial { 11.0 } else { 10.0 }))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(label)
        .accessibility_state(move || AccessibilityState {
            selected: active(),
            ..AccessibilityState::default()
        })
        .test_id(&format!("nav-{key}"))
        .style_when(active, move |s| if trial { s } else { s.bg(raised()) })
        .hover(move |s| {
            if trial {
                s.bg(|| {
                    if home_hero_overlay() {
                        alpha(0xffffff, 0.10)
                    } else {
                        alpha(0xffffff, 0.04)
                    }
                })
            } else {
                s.bg(hover())
            }
        })
        .active(|s| s.opacity(0.8))
        .on_press(move || match key {
            "discover" => state::open_discover(),
            "sources" => state::open_sources(),
            "duanju" => state::open_duanju(),
            "settings" if trial => open_settings_modal(),
            _ => state::go(route_for_key(key)),
        })
        .child(icon(
            icon_name,
            if trial { 16.0 } else { 17.0 },
            move || {
                if active() {
                    accent()
                } else if home_hero_overlay() {
                    alpha(0xffffff, 0.86)
                } else {
                    muted()
                }
            },
        ))
        .child(
            text(label)
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .style_when(active, |s| s.font_weight(FontWeight::SEMIBOLD))
                .text_color(move || {
                    if active() {
                        if trial { accent() } else { text_color() }
                    } else if home_hero_overlay() {
                        alpha(0xffffff, 0.86)
                    } else {
                        muted()
                    }
                }),
        )
        .children(if key == "favorites" {
            Some(counter(move || state::library().get().favorites.len()))
        } else if key == "history" {
            Some(counter(move || state::library().get().progress.len()))
        } else {
            None
        })
        .children((!trial).then(|| {
            view()
                .absolute()
                .left_0()
                .top(px(10.0))
                .w(px(2.5))
                .h(px(18.0))
                .rounded(px(1.5))
                .bg(accent)
                .opacity(move || if active() { 1.0_f32 } else { 0.0_f32 })
        }))
        .into_element()
}

fn route_for_key(key: &str) -> Route {
    match key {
        "home" => Route::Home,
        "following" => Route::Following,
        "movie" => Route::Channel(crate::discover::MediaKind::Movie),
        "tv" => Route::Channel(crate::discover::MediaKind::Tv),
        "show" => Route::Channel(crate::discover::MediaKind::Show),
        "anime" => Route::Channel(crate::discover::MediaKind::Anime),
        "discover" => Route::Discover,
        "sources" => Route::Sources,
        "duanju" => Route::Duanju,
        "favorites" => Route::Favorites,
        "live" => Route::Live,
        "history" => Route::History,
        _ => Route::Settings,
    }
}

fn counter(read: impl Fn() -> usize + 'static) -> AnyElement {
    view()
        .flex_1()
        .items_end()
        .child(
            text(move || {
                let count = read();
                if count == 0 {
                    String::new()
                } else {
                    count.to_string()
                }
            })
            .text_size(px(10.5))
            .text_color(faint()),
        )
        .into_element()
}

fn session_card() -> AnyElement {
    let session = state::session();
    let trial = crate::visual_preview::modern_shell();
    view()
        .m(px(if trial { 10.0 } else { 12.0 }))
        .p(px(if trial { 9.0 } else { 12.0 }))
        .rounded(px(if trial { 8.0 } else { 11.0 }))
        .bg(if trial { surface() } else { raised() })
        .border_1()
        .border_color(if trial { line() } else { border() })
        .gap(px(if trial { 4.0 } else { 6.0 }))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label("连接与实例设置".to_owned())
        .hover(|s| s.bg(hover()))
        .on_press(move || state::go(Route::Settings))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .child(status_dot())
                .child(
                    text(move || session.get().instance_label())
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text_color())
                        .min_w(px(0.0))
                        .truncate()
                        .number_of_lines(1),
                ),
        )
        .children((!trial).then(|| {
            text(move || session.get().status_text())
                .text_size(px(10.5))
                .text_color(muted())
                .line_height(nsh_core::LineHeight::Multiple(1.4))
                .number_of_lines(2)
        }))
        .child(when(move || session.get().demo(), demo_chip))
        .into_element()
}

fn status_dot() -> AnyElement {
    let session = state::session();
    view()
        .size(px(7.0))
        .rounded_full()
        .bg(move || {
            let state = session.get();
            if state.demo() {
                accent()
            } else if state.expired {
                danger()
            } else if state.connected() {
                success()
            } else {
                faint()
            }
        })
        .into_element()
}

fn topbar_stack_action(
    icon_name: Icon,
    label: &'static str,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyElement {
    view()
        .h(px(36.0))
        .px(px(8.0))
        .rounded(px(6.0))
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(label)
        .hover(|s| {
            s.bg(|| {
                if home_hero_overlay() {
                    alpha(0xffffff, 0.14)
                } else {
                    hover()
                }
            })
        })
        .on_press(on_press)
        .child(icon(icon_name, 14.5, move || {
            if active() {
                accent()
            } else if home_hero_overlay() {
                alpha(0xffffff, 0.90)
            } else {
                muted()
            }
        }))
        .child(text(label).text_size(px(10.0)).text_color(move || {
            if active() {
                accent()
            } else if home_hero_overlay() {
                alpha(0xffffff, 0.90)
            } else {
                muted()
            }
        }))
        .into_element()
}

fn topbar_brand() -> AnyElement {
    view()
        .w(px(sidebar_width() - 16.0))
        .h_full()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .window_drag(true)
        .child(
            view()
                .size(px(22.0))
                .rounded(px(6.0))
                .bg_linear_to_br()
                .gradient_from(badge_fill())
                .gradient_to(accent())
                .items_center()
                .justify_center()
                .child(
                    text("M")
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xffffff)),
                ),
        )
        .child(
            text("MoonTVPlus")
                .text_size(px(14.0))
                .font_weight(FontWeight::BOLD)
                .text_color(move || {
                    if home_hero_overlay() {
                        alpha(0xffffff, 0.96)
                    } else {
                        text_color()
                    }
                }),
        )
        .into_element()
}

fn topbar(search_ref: ElementRef, appearance: Option<AppearanceMenu>) -> AnyElement {
    effect(move || {
        if state::ui().get().search_focus {
            search_ref.focus();
            state::take_search_focus();
        }
    });
    if crate::visual_preview::modern_shell() {
        let can_back =
            computed(|| !state::nav().get().stack.is_empty() || state::route() == Route::Discover);
        let is_home_top = computed(home_hero_overlay);
        return view()
            .h(move || {
                px(if is_home_top.get() {
                    topbar_height() + 12.0
                } else {
                    topbar_height()
                })
            })
            .pb(move || px(if is_home_top.get() { 12.0 } else { 0.0 }))
            .px(px(16.0))
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .transition_colors()
            .duration(|| {
                if crate::visual_preview::motion_enabled() {
                    180.0_f32
                } else {
                    0.0_f32
                }
            })
            .ease_out()
            .style_when(
                move || is_home_top.get(),
                |s| {
                    s.bg_linear_to_b()
                        .gradient_from(alpha(0x0A0A0C, 0.78))
                        .gradient_via(alpha(0x0A0A0C, 0.36))
                        .gradient_to(alpha(0x0A0A0C, 0.0))
                },
            )
            .style_when(move || !is_home_top.get(), |s| s.bg(bg()))
            .child(topbar_brand())
            .child(when(
                move || can_back.get(),
                move || {
                    view()
                        .size(px(30.0))
                        .rounded_full()
                        .bg(move || {
                            if is_home_top.get() {
                                alpha(0xffffff, 0.14)
                            } else {
                                alpha(0x000000, 0.0)
                            }
                        })
                        .items_center()
                        .justify_center()
                        .focusable(true)
                        .focus_visible(keyboard_focus)
                        .role(AccessibilityRole::Button)
                        .label("返回上一页".to_owned())
                        .hover(|s| s.bg(hover()))
                        .on_press(move || {
                            if !state::nav().get().stack.is_empty() {
                                state::back();
                            } else if state::route() != Route::Home {
                                state::go(Route::Home);
                            }
                        })
                        .child(icon(Icon::ChevronLeft, 16.0, move || {
                            if is_home_top.get() {
                                alpha(0xffffff, 0.90)
                            } else {
                                muted()
                            }
                        }))
                },
            ))
            .child(search_bar(search_ref))
            .child(view().flex_1().h_full().window_drag(true))
            .child(topbar_stack_action(
                Icon::Play,
                "追剧",
                || state::route() == Route::Following,
                || state::go(Route::Following),
            ))
            .child(topbar_stack_action(
                Icon::History,
                "历史",
                || state::route() == Route::History,
                || state::go(Route::History),
            ))
            .child(topbar_stack_action(
                Icon::Bookmark,
                "收藏",
                || state::route() == Route::Favorites,
                || state::go(Route::Favorites),
            ))
            .child(topbar_stack_action(
                Icon::Settings,
                "设置",
                || global::<SettingsModalOpen>().get().0 || state::route() == Route::Settings,
                open_settings_modal,
            ))
            .children(appearance.map(AppearanceMenu::trigger))
            .child(status_button())
            .child(view().w(px(124.0)).flex_shrink_0())
            .into_element();
    }
    let route_label = computed(|| state::route().label());
    view()
        .h(px(TOPBAR_H))
        .px(px(26.0))
        .flex_row()
        .items_center()
        .gap(px(18.0))
        .border_b_1()
        .border_b_color(line())
        .child(
            view()
                .flex_1()
                .min_w(px(120.0))
                .gap(px(1.0))
                .child(
                    text(move || route_label.get())
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text_color()),
                )
                .child(
                    view()
                        .max_w(px(240.0))
                        .min_w(px(0.0))
                        .tooltip(
                            view()
                                .max_w(px(560.0))
                                .p(px(8.0))
                                .rounded(px(6.0))
                                .bg(surface())
                                .border_1()
                                .border_color(border())
                                .child(
                                    text(move || state::session().get().account_label())
                                        .text_size(px(11.0))
                                        .text_color(text_color()),
                                ),
                        )
                        .child(
                            text(move || state::session().get().account_label())
                                .text_size(px(10.5))
                                .text_color(faint())
                                .truncate()
                                .label(move || state::session().get().account_label()),
                        ),
                ),
        )
        .child(search_bar(search_ref))
        .child(status_button())
        .into_element()
}

fn search_backdrop() -> AnyElement {
    dynamic(move || {
        if !state::search_state().get().panel_open || state::route() == Route::Player {
            return view().into_element();
        }
        view()
            .absolute()
            .top(px(topbar_height()))
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(0.0))
            .z_index(79)
            .on_press(move |_: &PressEvent| state::close_search_panel())
            .into_element()
    })
    .into_element()
}

fn search_panel_overlay() -> AnyElement {
    dynamic(move || {
        if !state::search_state().get().panel_open || state::route() == Route::Player {
            return view().into_element();
        }
        SearchPanel::element(()).into_element()
    })
    .into_element()
}

#[component]
fn SearchPanel() -> impl IntoElement {
    on_key_with(
        "down",
        KeyOptions {
            when: When::Always,
            for_focus: true,
            ..Default::default()
        },
        move |_| state::move_suggestion(1),
    );
    on_key_with(
        "up",
        KeyOptions {
            when: When::Always,
            for_focus: true,
            ..Default::default()
        },
        move |_| state::move_suggestion(-1),
    );
    on_key_with(
        "escape",
        KeyOptions {
            when: When::Always,
            for_focus: true,
            ..Default::default()
        },
        move |_| state::close_search_panel(),
    );
    let animate = crate::visual_preview::motion_enabled();
    let revealed = signal(!animate);
    if animate {
        set_timeout(std::time::Duration::from_millis(16), move || {
            revealed.set(true)
        });
    }
    let search = state::search_state();
    dynamic(move || {
        let state_ = search.get();
        let has_query = !state_.draft.trim().is_empty();
        let trial = crate::visual_preview::modern_shell();
        let panel = view()
            .absolute()
            .top(px(topbar_height()))
            .w(px(if window().width.0 < 1180. { 350. } else { 410. }))
            .max_h(px(390.0))
            .p(px(12.0))
            .rounded(px(10.0))
            .bg(if crate::visual_preview::enabled() {
                preview_float()
            } else {
                alpha(0x10141b, 0.99)
            })
            .border_1()
            .border_color(if crate::visual_preview::enabled() {
                border()
            } else {
                accent_border(0.3)
            });
        let panel = if trial {
            let left_offset = if television_layout() || state::route() == Route::Discover {
                64.0
            } else {
                sidebar_width() + 62.0
            };
            panel.left(px(left_offset))
        } else {
            panel.right(px(26.0))
        };
        let panel = if animate {
            panel
                .opacity(move || if revealed.get() { 1.0_f32 } else { 0.86_f32 })
                .transition_opacity()
                .duration(140.0)
                .ease_out()
        } else {
            panel
        };
        panel
            .z_index(80)
            .gap(px(8.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        text(if has_query {
                            "搜索建议"
                        } else {
                            "搜索历史"
                        })
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(faint()),
                    )
                    .child(
                        view()
                            .size(px(22.0))
                            .rounded(px(5.0))
                            .items_center()
                            .justify_center()
                            .focusable(true)
                            .focus_visible(keyboard_focus)
                            .role(AccessibilityRole::Button)
                            .label("关闭搜索面板".to_owned())
                            .hover(|s| s.bg(hover()))
                            .on_press(move |_: &PressEvent| state::close_search_panel())
                            .child(icon(Icon::Close, 12.0, muted)),
                    ),
            )
            .children((!has_query && !state_.history.is_empty()).then(|| {
                view()
                    .gap(px(2.0))
                    .children(
                        state_
                            .history
                            .iter()
                            .take(7)
                            .map(|keyword| history_panel_row(keyword.clone())),
                    )
                    .child(view().flex_row().justify_end().child(button(
                        "清空历史".to_owned(),
                        Btn::Ghost,
                        state::clear_search_history,
                    )))
                    .into_element()
            }))
            .children((has_query && !state_.suggestions.is_empty()).then(|| {
                view()
                    .gap(px(2.0))
                    .children(
                        state_
                            .suggestions
                            .iter()
                            .enumerate()
                            .map(|(index, keyword)| {
                                suggestion_panel_row(
                                    keyword.clone(),
                                    state_.suggestion_index == Some(index),
                                )
                            }),
                    )
                    .into_element()
            }))
            .children((has_query && state_.suggestions.is_empty()).then(|| {
                text(if state_.phase == LoadPhase::Loading {
                    "正在搜索…"
                } else {
                    "按 Enter 搜索"
                })
                .text_size(px(11.5))
                .text_color(faint())
                .p(px(6.0))
            }))
            .children((!has_query && state_.history.is_empty()).then(|| {
                text("输入片名、类型或片源；按 Enter 或点搜索进入结果页")
                    .text_size(px(11.0))
                    .text_color(faint())
                    .p(px(6.0))
            }))
            .into_element()
    })
    .into_element()
}

fn history_panel_row(keyword: String) -> AnyElement {
    let search = keyword.clone();
    let remove = keyword.clone();
    view()
        .w_full()
        .h(px(34.0))
        .flex_row()
        .items_center()
        .rounded(px(6.0))
        .hover(|s| s.bg(hover()))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .px(px(8.0))
                .items_center()
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Button)
                .label(format!("搜索：{keyword}"))
                .on_press(move || state::search_for(search.clone()))
                .child(
                    text(keyword)
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(text_color()),
                ),
        )
        .child(
            view()
                .size(px(26.0))
                .rounded(px(5.0))
                .items_center()
                .justify_center()
                .focusable(true)
                .focus_visible(keyboard_focus)
                .role(AccessibilityRole::Button)
                .label(format!("删除搜索历史：{remove}"))
                .hover(|s| s.bg(hover()))
                .on_press(move |_: &PressEvent| state::remove_search_history(&remove))
                .child(icon(Icon::Close, 11.0, faint)),
        )
        .into_element()
}

fn suggestion_panel_row(keyword: String, active: bool) -> AnyElement {
    let search = keyword.clone();
    let kind = state::suggestion_kind_label(&keyword);
    let (tag, tag_bg) = match kind.as_str() {
        "电影" | "剧集" => (kind.clone(), info_tint()),
        "综艺" | "动漫" => (kind.clone(), accent_tint()),
        "短剧" => (kind.clone(), demo_tint()),
        _ => (kind.clone(), raised()),
    };
    view()
        .w_full()
        .h(px(36.0))
        .px(px(8.0))
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .rounded(px(6.0))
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
        .hover(|s| s.bg(hover()))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(format!("搜索：{keyword}"))
        .on_press(move || state::search_for(search.clone()))
        .child(
            view()
                .h(px(20.0))
                .px(px(6.0))
                .rounded(px(4.0))
                .bg(tag_bg)
                .items_center()
                .justify_center()
                .child(text(tag).text_size(px(9.5)).text_color(if active {
                    accent()
                } else {
                    muted()
                })),
        )
        .child(
            text(keyword)
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(11.5))
                .text_color(text_color()),
        )
        .into_element()
}

fn search_bar(search_ref: ElementRef) -> AnyElement {
    let search = state::search_state();
    let trial = crate::visual_preview::modern_shell();
    view()
        .w(px(if trial { 360.0 } else { 390.0 }))
        .flex_shrink(1.0)
        .min_w(px(160.0))
        .h(px(if trial { 34.0 } else { 36.0 }))
        .px(px(if trial { 13.0 } else { 10.0 }))
        .flex_row()
        .items_center()
        .gap(px(if trial { 8.0 } else { 7.0 }))
        .rounded(px(if trial { 17.0 } else { 9.0 }))
        .bg(move || {
            if trial {
                if home_hero_overlay() {
                    alpha(0xffffff, 0.15)
                } else {
                    raised()
                }
            } else {
                surface()
            }
        })
        .border_1()
        .border_color(move || {
            if trial {
                if home_hero_overlay() {
                    alpha(0xffffff, 0.16)
                } else {
                    alpha(0x000000, 0.0)
                }
            } else {
                border()
            }
        })
        .focus_within(|s| {
            s.border_color(if crate::visual_preview::modern_shell() {
                accent()
            } else {
                accent_border(0.55)
            })
        })
        .child(icon(Icon::Search, 15.0, move || {
            if home_hero_overlay() {
                alpha(0xffffff, 0.80)
            } else {
                faint()
            }
        }))
        .child(
            input()
                .element_ref(&search_ref)
                .test_id("global-search")
                .label("搜索片名、演员或片源")
                .flex_1()
                .h(px(30.0))
                .bg(alpha(0x000000, 0.0))
                .text_color(move || {
                    if home_hero_overlay() {
                        alpha(0xffffff, 0.96)
                    } else {
                        text_color()
                    }
                })
                .placeholder(if trial {
                    "搜索片名、演员或片源 (Ctrl+K)"
                } else {
                    "搜索片名、类型或片源  ·  Ctrl+K"
                })
                .placeholder_color(|| {
                    if home_hero_overlay() {
                        color(alpha(0xffffff, 0.68))
                    } else {
                        color(faint())
                    }
                })
                .text_size(px(12.5))
                .value(move || search.get().draft)
                .on_focus(move || {
                    state::open_search_panel();
                })
                .on_key_press(move |key: &str| {
                    if key.eq_ignore_ascii_case("escape") {
                        state::close_search_panel();
                    }
                })
                .on_change(move |value: &str| state::set_draft(value))
                .on_submit(move |_: &str| state::run_search()),
        )
        .child(when(
            move || !search.get().draft.is_empty(),
            move || {
                view()
                    .size(px(20.0))
                    .rounded_full()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(hover()))
                    .on_press(move || {
                        state::set_draft("");
                    })
                    .child(icon(Icon::Close, 12.0, muted))
            },
        ))
        .children(trial.then(|| {
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(view().w(px(1.0)).h(px(13.0)).bg(move || {
                    if home_hero_overlay() {
                        alpha(0xffffff, 0.25)
                    } else {
                        border()
                    }
                }))
                .child(
                    view()
                        .h(px(24.0))
                        .px(px(6.0))
                        .rounded(px(4.0))
                        .items_center()
                        .justify_center()
                        .focusable(true)
                        .focus_visible(keyboard_focus)
                        .role(AccessibilityRole::Button)
                        .label("打开片库筛选".to_owned())
                        .hover(|s| {
                            s.bg(|| {
                                if home_hero_overlay() {
                                    alpha(0xffffff, 0.14)
                                } else {
                                    hover()
                                }
                            })
                        })
                        .on_press(move || {
                            state::close_search_panel();
                            state::open_discover();
                        })
                        .child(
                            text("筛选")
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    if state::route() == Route::Discover {
                                        accent()
                                    } else if home_hero_overlay() {
                                        alpha(0xffffff, 0.90)
                                    } else {
                                        muted()
                                    }
                                }),
                        ),
                )
        }))
        .into_element()
}

fn status_button() -> AnyElement {
    let session = state::session();
    let trial = crate::visual_preview::modern_shell();
    view()
        .h(px(32.0))
        .px(px(if trial { 12.0 } else { 10.0 }))
        .rounded_full()
        .bg(move || {
            if trial {
                if home_hero_overlay() {
                    alpha(0xffffff, 0.15)
                } else {
                    raised()
                }
            } else {
                surface()
            }
        })
        .border_1()
        .border_color(move || {
            if trial {
                if home_hero_overlay() {
                    alpha(0xffffff, 0.20)
                } else {
                    alpha(0x000000, 0.0)
                }
            } else {
                border()
            }
        })
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label("连接状态".to_owned())
        .hover(|s| {
            s.bg(|| {
                if home_hero_overlay() {
                    alpha(0xffffff, 0.25)
                } else {
                    hover()
                }
            })
        })
        .on_press(move || {
            if session.get_untracked().guest() {
                state::open_guest_login();
            } else {
                state::go(Route::Settings);
            }
        })
        .child(view().size(px(6.0)).rounded_full().bg(move || {
            let state = session.get();
            if state.demo() {
                accent()
            } else if state.connected() {
                success()
            } else if state.expired {
                danger()
            } else {
                faint()
            }
        }))
        .child(
            text(move || {
                let state = session.get();
                if state.demo() {
                    if trial {
                        "演示模式".to_owned()
                    } else {
                        "演示".to_owned()
                    }
                } else if state.expired {
                    "会话过期".to_owned()
                } else if state.connected() {
                    "已连接".to_owned()
                } else {
                    "登录实例".to_owned()
                }
            })
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(move || {
                if trial {
                    if home_hero_overlay() {
                        alpha(0xffffff, 0.96)
                    } else {
                        text_color()
                    }
                } else {
                    muted()
                }
            }),
        )
        .into_element()
}
