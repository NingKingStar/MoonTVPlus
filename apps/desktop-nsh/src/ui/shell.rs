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

#[component]
pub fn Shell() -> impl IntoElement {
    let search_ref = element_ref();
    let window = current_window();
    effect({
        let window = window.clone();
        move || {
            let mut title_bar = TitleBarOptions::default();
            title_bar.style = TitleBarStyle::Hidden;
            title_bar.height = Some(Points(40.0));
            let mut attributes = WindowAttributes::default();
            attributes.title_bar = Some(title_bar);
            attributes.min_size = Some(Some(Size::new(Points(1100.0), Points(700.0))));
            window.set(attributes);
            window.set_placement(load_window_placement());
            crate::logbook::event(
                "window_chrome",
                serde_json::json!({"style": "hidden", "height": 40}),
            );
        }
    });
    let player_fullscreen = computed(|| state::player().get().fullscreen);
    let titlebar_visible = computed(|| {
        state::route() != Route::Player
            || (!state::player().get().fullscreen && state::player_top_chrome().get().0)
    });
    effect({
        let window = window.clone();
        move || {
            let hidden = state::route() == Route::Player
                && (!state::player_top_chrome().get().0 || player_fullscreen.get());
            let player_mode = state::route() == Route::Player;
            let mut title_bar = TitleBarOptions::default();
            title_bar.style = TitleBarStyle::Hidden;
            title_bar.height = Some(Points(if hidden { 0.1 } else { 40.0 }));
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
            if let Ok(json) = serde_json::to_string(&state.placement) {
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
            if state::route() == Route::Player {
                state::save_progress(true);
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
                shell_titlebar()
            } else {
                view().h(px(0.0)).into_element()
            }
        }))
        .child(dynamic(move || {
            view()
                .flex_1()
                .child(if state::route() == Route::Player {
                    view()
                        .flex_1()
                        .bg(STAGE)
                        .child(PlayerPage::element(()))
                        .into_element()
                } else {
                    view()
                        .flex_1()
                        .flex_row()
                        .bg(BG)
                        .child(sidebar())
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(topbar(search_ref))
                                .child(view().flex_1().min_h(px(0.0)).child(dynamic(move || {
                                    match state::route() {
                                        Route::Connect => pages::connect_page(),
                                        Route::Home => pages::home_page(),
                                        Route::Discover => pages::discover_page(),
                                        Route::Sources => pages::source_browse_page(),
                                        Route::Duanju => pages::duanju_page(),
                                        Route::Search => pages::search_page(),
                                        Route::Detail(_) => pages::detail_page(),
                                        Route::Favorites => pages::favorites_page(),
                                        Route::History => pages::history_page(),
                                        Route::Settings => pages::settings_page(),
                                        Route::Player => PlayerPage::element(()).into_element(),
                                    }
                                }))),
                        )
                        .into_element()
                })
                .into_element()
        }))
        .child(toast_overlay())
        .child(search_panel_overlay())
        .into_element()
}

fn shell_titlebar() -> AnyElement {
    view()
        .w_full()
        .h(px(40.0))
        .px(px(12.0))
        .flex_row()
        .items_center()
        .gap(px(9.0))
        .bg(rgb(0x0c0f14))
        .border_b_1()
        .border_b_color(LINE)
        .overflow_hidden()
        .window_drag(true)
        .child(
            view()
                .size(px(22.0))
                .rounded(px(6.0))
                .bg(ACCENT)
                .items_center()
                .justify_center()
                .child(
                    text("M")
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ON_ACCENT),
                ),
        )
        .child(
            text("MoonTVPlus")
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(TEXT),
        )
        .child(view().flex_1())
        // NSH's hidden title bar draws its three system controls in this
        // right edge (46pt each). Keep our title/logo clear of them.
        .child(view().w(px(138.0)).flex_shrink_0())
        .into_element()
}

fn sidebar() -> AnyElement {
    view()
        .w(px(SIDEBAR_W))
        .h_full()
        .bg(SIDEBAR)
        .border_r_1()
        .border_r_color(LINE)
        .flex_col()
        .child(brand())
        .child(
            view()
                .px(px(14.0))
                .pt(px(14.0))
                .gap(px(3.0))
                .child(
                    text("浏览".to_owned())
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(FAINT)
                        .letter_spacing(px(1.2))
                        .px(px(10.0))
                        .pb(px(6.0)),
                )
                .child(nav_row("home", "首页", Icon::Home))
                .child(nav_row("discover", "发现", Icon::Grid))
                .child(nav_row("sources", "单源", Icon::Server))
                .child(nav_row("duanju", "短剧", Icon::Film))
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
                        .text_color(FAINT)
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
                .gradient_from(rgb(0xf0c583))
                .gradient_to(rgb(0xb77b35))
                .items_center()
                .justify_center()
                .child(icon(Icon::Film, 19.0, || rgb(0x1b1307))),
        )
        .child(
            view()
                .gap(px(1.0))
                .child(
                    text("MoonTVPlus")
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(TEXT)
                        .letter_spacing(px(0.2)),
                )
                .child(
                    text(format!("NSH 原生 · {}", env!("CARGO_PKG_VERSION")))
                        .text_size(px(10.5))
                        .text_color(FAINT)
                        .letter_spacing(px(0.4)),
                ),
        )
        .into_element()
}

fn nav_row(key: &'static str, label: &'static str, icon_name: Icon) -> AnyElement {
    let active = move || state::route().nav_key() == Some(key);
    view()
        .h(px(38.0))
        .px(px(10.0))
        .rounded(px(9.0))
        .flex_row()
        .relative()
        .items_center()
        .gap(px(10.0))
        .focusable(true)
        .role(AccessibilityRole::Button)
        .label(label)
        .accessibility_state(move || AccessibilityState {
            selected: active(),
            ..AccessibilityState::default()
        })
        .style_when(active, |s| s.bg(RAISED))
        .hover(|s| s.bg(HOVER))
        .active(|s| s.opacity(0.8))
        .on_press(move || match key {
            "discover" => state::open_discover(),
            "sources" => state::open_sources(),
            "duanju" => state::open_duanju(),
            _ => state::go(route_for_key(key)),
        })
        .child(icon(
            icon_name,
            17.0,
            move || if active() { ACCENT } else { MUTED },
        ))
        .child(
            text(label)
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .style_when(active, |s| s.font_weight(FontWeight::SEMIBOLD))
                .text_color(move || if active() { TEXT } else { MUTED }),
        )
        .children(if key == "favorites" {
            Some(counter(move || state::library().get().favorites.len()))
        } else if key == "history" {
            Some(counter(move || state::library().get().progress.len()))
        } else {
            None
        })
        .child(
            view()
                .absolute()
                .left_0()
                .top(px(10.0))
                .w(px(2.5))
                .h(px(18.0))
                .rounded(px(1.5))
                .bg(ACCENT)
                .opacity(move || if active() { 1.0_f32 } else { 0.0_f32 }),
        )
        .into_element()
}

fn route_for_key(key: &str) -> Route {
    match key {
        "home" => Route::Home,
        "discover" => Route::Discover,
        "sources" => Route::Sources,
        "duanju" => Route::Duanju,
        "favorites" => Route::Favorites,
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
            .text_color(FAINT),
        )
        .into_element()
}

fn session_card() -> AnyElement {
    let session = state::session();
    view()
        .m(px(12.0))
        .p(px(12.0))
        .rounded(px(11.0))
        .bg(RAISED)
        .border_1()
        .border_color(BORDER)
        .gap(px(6.0))
        .focusable(true)
        .role(AccessibilityRole::Button)
        .label("连接与实例设置".to_owned())
        .hover(|s| s.bg(HOVER))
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
                        .text_color(TEXT)
                        .number_of_lines(1),
                ),
        )
        .child(
            text(move || session.get().status_text())
                .text_size(px(10.5))
                .text_color(MUTED)
                .line_height(nsh_core::LineHeight::Multiple(1.4))
                .number_of_lines(2),
        )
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
                ACCENT
            } else if state.expired {
                DANGER
            } else if state.connected() {
                SUCCESS
            } else {
                FAINT
            }
        })
        .into_element()
}

fn topbar(search_ref: ElementRef) -> AnyElement {
    effect(move || {
        if state::ui().get().search_focus {
            search_ref.focus();
            state::take_search_focus();
        }
    });
    let route_label = computed(|| state::route().label());
    view()
        .h(px(TOPBAR_H))
        .px(px(26.0))
        .flex_row()
        .items_center()
        .gap(px(18.0))
        .border_b_1()
        .border_b_color(LINE)
        .child(
            view()
                .flex_1()
                .min_w(px(120.0))
                .gap(px(1.0))
                .child(
                    text(move || route_label.get())
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(TEXT),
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
                                .bg(rgb(0x10141b))
                                .border_1()
                                .border_color(BORDER)
                                .child(
                                    text(move || state::session().get().account_label())
                                        .text_size(px(11.0))
                                        .text_color(TEXT),
                                ),
                        )
                        .child(
                            text(move || state::session().get().account_label())
                                .text_size(px(10.5))
                                .text_color(FAINT)
                                .truncate()
                                .label(move || state::session().get().account_label()),
                        ),
                ),
        )
        .child(search_bar(search_ref))
        .child(status_button())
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
    on_key("escape", move |_| state::close_search_panel());
    let search = state::search_state();
    dynamic(move || {
        let state_ = search.get();
        let has_query = !state_.draft.trim().is_empty();
        view()
            .absolute()
            .top(px(TOPBAR_H))
            .right(px(26.0))
            .w(px(390.0))
            .max_h(px(480.0))
            .p(px(10.0))
            .rounded(px(10.0))
            .bg(alpha(0x10141b, 0.99))
            .border_1()
            .border_color(alpha(0xe9b872, 0.3))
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
                        .text_color(FAINT),
                    )
                    .child(
                        view()
                            .size(px(22.0))
                            .rounded(px(5.0))
                            .items_center()
                            .justify_center()
                            .focusable(true)
                            .role(AccessibilityRole::Button)
                            .label("关闭搜索面板".to_owned())
                            .hover(|s| s.bg(HOVER))
                            .on_press(move |_: &PressEvent| state::close_search_panel())
                            .child(icon(Icon::Close, 12.0, || MUTED)),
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
                .text_color(FAINT)
                .p(px(6.0))
            }))
            .children((!has_query && state_.history.is_empty()).then(|| {
                text("输入片名、类型或片源；按 Enter 或点搜索进入结果页")
                    .text_size(px(11.0))
                    .text_color(FAINT)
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
        .hover(|s| s.bg(HOVER))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .px(px(8.0))
                .items_center()
                .focusable(true)
                .role(AccessibilityRole::Button)
                .label(format!("搜索：{keyword}"))
                .on_press(move || state::search_for(search.clone()))
                .child(
                    text(keyword)
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(TEXT),
                ),
        )
        .child(
            view()
                .size(px(26.0))
                .rounded(px(5.0))
                .items_center()
                .justify_center()
                .focusable(true)
                .role(AccessibilityRole::Button)
                .label(format!("删除搜索历史：{remove}"))
                .hover(|s| s.bg(HOVER))
                .on_press(move |_: &PressEvent| state::remove_search_history(&remove))
                .child(icon(Icon::Close, 11.0, || FAINT)),
        )
        .into_element()
}

fn suggestion_panel_row(keyword: String, active: bool) -> AnyElement {
    let search = keyword.clone();
    let kind = state::suggestion_kind_label(&keyword);
    let (tag, tag_bg) = match kind.as_str() {
        "电影" | "剧集" => (kind.clone(), alpha(0x86b4ff, 0.16)),
        "综艺" | "动漫" => (kind.clone(), alpha(0xbe8cff, 0.16)),
        "短剧" => (kind.clone(), DEMO_TINT),
        _ => (kind.clone(), RAISED),
    };
    view()
        .w_full()
        .h(px(36.0))
        .px(px(8.0))
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .rounded(px(6.0))
        .bg(if active { RAISED } else { alpha(0x000000, 0.0) })
        .border_1()
        .border_color(if active {
            alpha(0xe9b872, 0.4)
        } else {
            alpha(0x000000, 0.0)
        })
        .hover(|s| s.bg(HOVER))
        .focusable(true)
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
                    ACCENT
                } else {
                    MUTED
                })),
        )
        .child(
            text(keyword)
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(11.5))
                .text_color(TEXT),
        )
        .into_element()
}

fn search_bar(search_ref: ElementRef) -> AnyElement {
    let search = state::search_state();
    view()
        .w(px(390.0))
        .flex_shrink(1.0)
        .min_w(px(160.0))
        .h(px(36.0))
        .px(px(10.0))
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .rounded(px(9.0))
        .bg(SURFACE)
        .border_1()
        .border_color(BORDER)
        .focus_within(|s| s.border_color(alpha(0xe9b872, 0.55)))
        .child(icon(Icon::Search, 15.0, || FAINT))
        .child(
            input()
                .element_ref(&search_ref)
                .flex_1()
                .h(px(32.0))
                .bg(alpha(0x000000, 0.0))
                .text_color(TEXT)
                .placeholder("搜索片名、类型或片源  ·  Ctrl+K".to_owned())
                .placeholder_color(FAINT)
                .text_size(px(12.5))
                .value(move || search.get().draft)
                .on_focus(move || {
                    state::open_search_panel();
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
                    .hover(|s| s.bg(HOVER))
                    .on_press(move || {
                        state::set_draft("");
                    })
                    .child(icon(Icon::Close, 12.0, || MUTED))
            },
        ))
        .into_element()
}

fn status_button() -> AnyElement {
    let session = state::session();
    view()
        .h(px(30.0))
        .px(px(10.0))
        .rounded_full()
        .bg(SURFACE)
        .border_1()
        .border_color(BORDER)
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .focusable(true)
        .role(AccessibilityRole::Button)
        .label("连接状态".to_owned())
        .hover(|s| s.bg(HOVER))
        .on_press(move || state::go(Route::Settings))
        .child(view().size(px(6.0)).rounded_full().bg(move || {
            let state = session.get();
            if state.demo() {
                ACCENT
            } else if state.connected() {
                SUCCESS
            } else if state.expired {
                DANGER
            } else {
                FAINT
            }
        }))
        .child(
            text(move || {
                let state = session.get();
                if state.demo() {
                    "演示".to_owned()
                } else if state.expired {
                    "会话过期".to_owned()
                } else if state.connected() {
                    "已连接".to_owned()
                } else {
                    "未连接".to_owned()
                }
            })
            .text_size(px(10.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(MUTED),
        )
        .into_element()
}
