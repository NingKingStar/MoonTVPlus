//! Shared product widgets: buttons, chips, posters, cards, empty states,
//! toasts. They are native views, not a web component set.

use nsh_core::{element::AdaptiveColor, geometry::px, prelude::*};

use crate::{
    model::{Work, percent_label},
    state::{self, ToastTone},
    ui::{
        icons::{Icon, icon},
        theme::*,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

pub fn button(
    label: impl Into<String> + 'static,
    kind: Btn,
    on_press: impl Fn() + 'static,
) -> AnyElement {
    button_enabled(label, kind, || false, on_press)
}

pub fn button_enabled(
    label: impl Into<String> + 'static,
    kind: Btn,
    disabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyElement {
    let label = label.into();
    let preview = crate::visual_preview::styled();
    let preview_action = if crate::visual_preview::modern_shell() {
        action()
    } else {
        preview_accent()
    };
    let (bg, fg, border) = match kind {
        Btn::Primary if preview => (
            preview_action,
            if crate::visual_preview::modern_shell() {
                on_accent()
            } else {
                rgb(0x181221).into()
            },
            preview_action,
        ),
        Btn::Secondary if preview => (preview_surface(), text_color(), preview_surface()),
        Btn::Primary => (action(), on_accent(), action()),
        Btn::Secondary => (raised(), text_color(), border()),
        Btn::Ghost => (alpha(0x000000, 0.0), muted(), alpha(0x000000, 0.0)),
        Btn::Danger => (danger_tint(), danger(), danger_border(0.35)),
    };
    view()
        .h(px(if super::shell::television_layout() {
            48.0
        } else {
            36.0
        }))
        .px(px(16.0))
        .rounded(px(RADIUS_CONTROL))
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .focusable(true)
        .disabled(disabled)
        .disabled_style(|s| s.bg(raised()).border_color(line()).text_color(faint()))
        .focus_visible(keyboard_focus)
        .focus(move |s| {
            if preview {
                s.ring(px(2.0)).ring_color(preview_focus())
            } else {
                s
            }
        })
        .role(AccessibilityRole::Button)
        .label(label.clone())
        .self_start()
        .hover(move |s| {
            s.bg(match kind {
                Btn::Primary if preview && !crate::visual_preview::modern_shell() => {
                    rgb(0xdacdff).into()
                }
                Btn::Secondary | Btn::Ghost if preview => preview_hover(),
                Btn::Primary => accent_bright(),
                Btn::Secondary | Btn::Ghost => hover(),
                Btn::Danger => danger_border(0.18),
            })
        })
        .active(|s| s.opacity(0.82))
        .on_press(on_press)
        .child(
            text(label)
                .text_size(px(if super::shell::television_layout() {
                    17.0
                } else {
                    13.5
                }))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if disabled() { faint() } else { fg })
                .number_of_lines(1),
        )
        .into_element()
}

pub fn icon_button(
    icon_name: Icon,
    label: &'static str,
    on_press: impl Fn() + 'static,
) -> AnyElement {
    view()
        .size(px(34.0))
        .rounded(px(RADIUS_CONTROL))
        .items_center()
        .justify_center()
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(label)
        .hover(|s| s.bg(hover()))
        .active(|s| s.opacity(0.75))
        .on_press(on_press)
        .child(icon(icon_name, 18.0, muted))
        .into_element()
}

pub fn chip(
    label: impl Into<String> + 'static,
    fg: AdaptiveColor,
    bg: AdaptiveColor,
) -> AnyElement {
    let label = label.into();
    view()
        .h(px(22.0))
        .px(px(9.0))
        .rounded_full()
        .bg(bg)
        .flex_row()
        .items_center()
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .number_of_lines(1),
        )
        .into_element()
}

pub fn demo_chip() -> AnyElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(view().size(px(6.0)).rounded_full().bg(accent()))
        .child(
            text("演示数据".to_owned())
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(accent()),
        )
        .into_element()
}

/// A title card stands in for a poster: typography and geometry, not a
/// fabricated photograph. A real poster URL, when the API has one, covers it.
pub fn poster(work: &Work, compact: bool) -> AnyElement {
    if crate::visual_preview::modern_shell() || crate::visual_preview::styled() {
        return preview_art(work, false);
    }
    let (top, bottom, ink) = poster_colors(&work.title);
    let title_size = 18.0;
    let image_src = work.poster.clone();
    let failed = signal(false);
    let has_image = !image_src.is_empty();
    view()
        .w_full()
        .aspect_ratio(2.0 / 3.0)
        .rounded(px(RADIUS_CARD))
        .overflow_hidden()
        .bg_linear_to_b()
        .gradient_from(top)
        .gradient_to(bottom)
        .border_1()
        .border_color(alpha(0xffffff, 0.06))
        .child(
            // A large, quiet geometric mark: a film ring, off the corner.
            view()
                .absolute()
                .right(px(-34.0))
                .top(px(-26.0))
                .size(px(150.0))
                .rounded_full()
                .border_1()
                .border_color(alpha(0xffffff, 0.07)),
        )
        .child(
            view()
                .absolute()
                .right(px(24.0))
                .top(px(46.0))
                .size(px(64.0))
                .rounded_full()
                .bg(alpha(0x000000, 0.16)),
        )
        .child(
            view()
                .absolute()
                .left(px(14.0))
                .right(px(14.0))
                .top(px(13.0))
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(if work.year.is_empty() {
                        "片单".to_owned()
                    } else {
                        work.year.clone()
                    })
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(alpha(0xffffff, 0.55))
                    .letter_spacing(px(1.2)),
                )
                .child(
                    text("MOONTV")
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(alpha(0xffffff, 0.35))
                        .letter_spacing(px(1.4)),
                ),
        )
        .child(
            view()
                .absolute()
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(0.0))
                .h(px(if compact { 110.0 } else { 150.0 }))
                .bg_linear_to_b()
                .gradient_from(alpha(0x000000, 0.0))
                .gradient_to(alpha(0x000000, 0.72)),
        )
        .child(
            view()
                .absolute()
                .left(px(14.0))
                .right(px(14.0))
                .bottom(px(16.0))
                .gap(px(5.0))
                .child(
                    text(
                        work.genres
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "原生播放".to_owned()),
                    )
                    .text_size(px(9.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .number_of_lines(1)
                    .letter_spacing(px(0.6)),
                )
                .child(
                    text(work.title.clone())
                        .text_size(px(title_size))
                        .font_weight(FontWeight::BOLD)
                        .text_color(alpha(0xffffff, 0.96))
                        .line_height(nsh_core::LineHeight::Multiple(1.12))
                        .number_of_lines(2),
                ),
        )
        .children(has_image.then(|| {
            when(
                move || !failed.get(),
                move || {
                    image(image_src.clone())
                        .size_full()
                        .object_fit(ResizeMode::Cover)
                        .on_error(move |_: &str| failed.set(true))
                },
            )
        }))
        .into_element()
}

pub fn preview_art(work: &Work, landscape: bool) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    let demo_art = if !trial || state::session().get_untracked().demo() {
        crate::visual_preview::art(&work.title, landscape)
    } else {
        String::new()
    };
    let curated = if trial && landscape {
        crate::ui::pages::home_curation::landscape_cover_for(&work.title).unwrap_or_default()
    } else {
        String::new()
    };
    let src = if !curated.is_empty() {
        curated
    } else if trial && demo_art.is_empty() {
        work.poster.clone()
    } else {
        demo_art
    };
    let originals = stored(crate::catalog_channels::artwork(
        &state::session().get_untracked().base,
        &src,
        &state::settings().get_untracked().channels,
    ));
    let attempt = signal(0usize);
    let badge_text = if !trial || landscape {
        String::new()
    } else if work.candidates.len() > 1 {
        format!("{} 源", work.candidates.len())
    } else {
        String::new()
    };
    let bottom_right = if !trial || landscape {
        String::new()
    } else if let Some(first) = work.candidates.first() {
        let eps = first.episode_count();
        if eps > 1 {
            format!("全 {eps} 集")
        } else if !first.remarks.is_empty() {
            first.remarks.clone()
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let art_hovered = signal(false);
    let art_box = view()
        .w_full()
        .aspect_ratio(if landscape {
            16.0 / 9.0
        } else if trial {
            0.71
        } else {
            2.0 / 3.0
        })
        .rounded(px(9.0))
        .relative()
        .overflow_hidden()
        .bg_linear_to_b()
        .gradient_from(preview_hover())
        .gradient_to(preview_surface())
        .items_center()
        .justify_center();
    let art_box = if trial {
        art_box
            .on_mouse_enter(move |_: &MouseEvent| art_hovered.set(true))
            .on_mouse_leave(move |_: &MouseEvent| art_hovered.set(false))
    } else {
        art_box
    };
    art_box
        .child(icon(Icon::Film, if landscape { 22.0 } else { 32.0 }, muted))
        .children(trial.then(|| {
            text(work.title.clone())
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted())
                .mt(px(6.0))
                .px(px(8.0))
                .number_of_lines(1)
        }))
        .children((!src.is_empty()).then(|| {
            dynamic(move || {
                let index = attempt.get();
                let Some(source) = originals.get().get(index).cloned() else {
                    return view().into_element();
                };
                let img = image(source)
                    .absolute()
                    .size_full()
                    .object_fit(ResizeMode::Cover)
                    .on_error(move |_: &str| {
                        if attempt.get_untracked() == index {
                            attempt.set(index + 1);
                        }
                    });
                if trial {
                    img.scale(move || {
                        if art_hovered.get() && crate::visual_preview::motion_enabled() {
                            1.04_f32
                        } else {
                            1.0_f32
                        }
                    })
                    .transition_transform()
                    .duration(|| {
                        if crate::visual_preview::motion_enabled() {
                            180.0_f32
                        } else {
                            0.0_f32
                        }
                    })
                    .ease_out()
                    .into_element()
                } else {
                    img.into_element()
                }
            })
        }))
        .children(trial.then(|| {
            view()
                .size(px(38.0))
                .rounded_full()
                .bg(alpha(0x000000, 0.56))
                .border_1()
                .border_color(alpha(0xffffff, 0.28))
                .items_center()
                .justify_center()
                .pointer_events(PointerEvents::None)
                .opacity(move || if art_hovered.get() { 1.0_f32 } else { 0.0_f32 })
                .transition_opacity()
                .duration(|| {
                    if crate::visual_preview::motion_enabled() {
                        150.0_f32
                    } else {
                        0.0_f32
                    }
                })
                .ease_out()
                .child(icon(Icon::Play, 16.0, || rgb(0xffffff)))
        }))
        .children((trial && !landscape && !work.year.is_empty()).then(|| {
            view()
                .absolute()
                .top(px(6.0))
                .left(px(7.0))
                .px(px(5.0))
                .py(px(1.5))
                .rounded(px(4.0))
                .bg(alpha(0x000000, 0.52))
                .pointer_events(PointerEvents::None)
                .child(
                    text(work.year.clone())
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(0xffffff)),
                )
        }))
        .children((!badge_text.is_empty()).then(|| {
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
                    text(badge_text)
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xffffff)),
                )
        }))
        .children((!bottom_right.is_empty()).then(|| {
            view()
                .absolute()
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(0.0))
                .h(px(30.0))
                .px(px(8.0))
                .pb(px(5.0))
                .bg_linear_to_b()
                .gradient_from(alpha(0x000000, 0.0))
                .gradient_to(alpha(0x000000, 0.74))
                .flex_row()
                .items_end()
                .justify_end()
                .pointer_events(PointerEvents::None)
                .child(
                    text(bottom_right)
                        .text_size(px(10.5))
                        .text_color(rgb(0xffffff))
                        .number_of_lines(1),
                )
        }))
        .into_element()
}

pub fn work_card(work: &Work, progress: Option<f32>) -> AnyElement {
    let work_for_press = work.clone();
    let trial = crate::visual_preview::modern_shell();
    let sources = work.candidates.len();
    let source_label = work
        .candidates
        .first()
        .map(|c| c.source_name.clone())
        .unwrap_or_default();
    let meta = if trial && !work.genres.is_empty() {
        work.genres.join(" · ")
    } else if work.year.is_empty() {
        format!("{sources} 个片源")
    } else if sources > 1 {
        format!("{} · {} 个片源", work.year, sources)
    } else {
        format!("{} · {}", work.year, source_label)
    };
    let preview = crate::visual_preview::styled();
    let card_hovered = signal(false);
    let card = view()
        .gap(px(8.0))
        .rounded(px(RADIUS_CARD))
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Button)
        .label(work.title.clone())
        .test_id(&format!("work-card-{}-{}", work.title, work.year))
        .on_mouse_enter(move |_: &MouseEvent| card_hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| card_hovered.set(false))
        .hover(move |s| {
            if trial {
                s
            } else if preview {
                s.bg(preview_hover())
            } else {
                s.opacity(0.94)
            }
        });
    let card = if trial {
        card
    } else {
        card.active(|s| s.opacity(0.82))
    };
    let card = if preview {
        card.focus(|s| s.ring(px(2.0)).ring_color(preview_focus()))
            .transition_colors()
            .duration(|| {
                if crate::visual_preview::motion_enabled() {
                    110.0_f32
                } else {
                    0.0
                }
            })
            .ease_out()
    } else {
        card
    };
    card.on_press(move || state::open_detail(work_for_press.clone(), None))
        .child(poster(work, true))
        .child(
            view()
                .px(px(2.0))
                .gap(px(3.0))
                .child(
                    text(work.title.clone())
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            if trial && card_hovered.get() {
                                accent()
                            } else {
                                text_color()
                            }
                        })
                        .number_of_lines(1),
                )
                .child(
                    text(meta)
                        .text_size(px(11.5))
                        .text_color(muted())
                        .number_of_lines(1),
                )
                .children(progress.map(|percent| {
                    view()
                        .pt(px(3.0))
                        .gap(px(3.0))
                        .child(progress_bar(percent, 3.0))
                        .child(
                            text(percent_label(percent))
                                .text_size(px(10.0))
                                .text_color(faint()),
                        )
                })),
        )
        .into_element()
}

pub fn progress_bar(percent: f32, height: f32) -> AnyElement {
    let accent = if crate::visual_preview::styled() {
        preview_accent()
    } else {
        accent()
    };
    view()
        .w_full()
        .h(px(height))
        .rounded_full()
        .bg(if crate::visual_preview::modern_shell() {
            line()
        } else {
            alpha(0xffffff, 0.10)
        })
        .overflow_hidden()
        .child(
            view()
                .h_full()
                .w(percentage(percent.clamp(0.0, 1.0)))
                .self_start()
                .flex_none()
                .rounded_full()
                .bg(accent),
        )
        .into_element()
}

/// Compact artwork for the focus selector, history and continue-watching rows.
pub fn cover_layer(work: &Work, landscape: bool) -> AnyElement {
    let session = state::session().get_untracked();
    let account_art = if landscape {
        crate::ui::pages::home_curation::account_hero_portrait(work)
    } else {
        None
    };
    let fit = if account_art == Some(true) {
        ResizeMode::Contain
    } else {
        ResizeMode::Cover
    };
    let local = if session.demo() {
        crate::visual_preview::art(&work.title, landscape)
    } else {
        String::new()
    };
    let curated = if landscape && account_art.is_none() {
        crate::ui::pages::home_curation::landscape_cover_for(&work.title).unwrap_or_default()
    } else {
        String::new()
    };
    let src = if !curated.is_empty() {
        &curated
    } else if local.is_empty() {
        &work.poster
    } else {
        &local
    };
    let urls = stored(crate::catalog_channels::artwork(
        &session.base,
        src,
        &state::settings().get_untracked().channels,
    ));
    let attempt = signal(0usize);
    dynamic(move || {
        let index = attempt.get();
        let Some(url) = urls.get().get(index).cloned() else {
            return view().into_element();
        };
        image(url)
            .absolute()
            .size_full()
            .object_fit(fit)
            .on_error(move |_: &str| {
                if attempt.get_untracked() == index {
                    attempt.set(index + 1);
                }
            })
            .into_element()
    })
}

pub fn poster_thumb(work: &Work, width: f32) -> AnyElement {
    let (top, bottom, _) = poster_colors(&work.title);
    let initial = work.title.chars().next().unwrap_or('片').to_string();
    view()
        .w(px(width))
        .relative()
        .aspect_ratio(2.0 / 3.0)
        .rounded(px(8.0))
        .overflow_hidden()
        .bg_linear_to_b()
        .gradient_from(top)
        .gradient_to(bottom)
        .items_center()
        .justify_center()
        .child(
            text(initial)
                .text_size(px(width * 0.40))
                .font_weight(FontWeight::BOLD)
                .text_color(alpha(0xffffff, 0.82)),
        )
        .child(cover_layer(work, false))
        .into_element()
}

pub fn section_header(
    title: impl Into<String>,
    subtitle: Option<String>,
    action: Option<AnyElement>,
) -> AnyElement {
    let title = title.into();
    view()
        .flex_row()
        .items_end()
        .justify_between()
        .gap_3()
        .child(
            view()
                .flex_1()
                .gap(px(3.0))
                .child(h2(title))
                .children(subtitle.map(|subtitle| {
                    text(subtitle)
                        .text_size(px(12.0))
                        .text_color(muted())
                        .number_of_lines(1)
                })),
        )
        .children(action)
        .into_element()
}

pub fn empty_state(
    icon_name: Icon,
    title: impl Into<String>,
    body: impl Into<String>,
    action: Option<AnyElement>,
) -> AnyElement {
    let title = title.into();
    let body = body.into();
    let trial = crate::visual_preview::modern_shell();
    view()
        .w_full()
        .py(px(if trial { 52.0 } else { 30.0 }))
        .px(px(24.0))
        .items_center()
        .gap(px(if trial { 12.0 } else { 10.0 }))
        .child(
            view()
                .w(px(if trial { 82.0 } else { 52.0 }))
                .h(px(if trial { 60.0 } else { 52.0 }))
                .rounded(px(if trial { 12.0 } else { 15.0 }))
                .bg(if trial { ep_cell() } else { raised() })
                .border_1()
                .border_color(if trial {
                    alpha(0x000000, 0.0)
                } else {
                    border()
                })
                .items_center()
                .justify_center()
                .child(icon(
                    icon_name,
                    if trial { 26.0 } else { 22.0 },
                    if trial { muted } else { accent },
                )),
        )
        .child(
            text(title)
                .text_size(px(16.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text_color())
                .text_center(),
        )
        .child(
            text(body)
                .text_size(px(12.5))
                .text_color(muted())
                .line_height(nsh_core::LineHeight::Multiple(1.55))
                .text_center()
                .max_w(px(420.0)),
        )
        .children(action)
        .into_element()
}

pub fn field_label(label: impl Into<String>) -> AnyElement {
    let label = label.into();
    text(label)
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted())
        .into_element()
}

pub fn switch(on: bool, on_change: impl Fn(bool) + 'static) -> AnyElement {
    let next = !on;
    view()
        .w(px(44.0))
        .h(px(24.0))
        .p(px(3.0))
        .rounded_full()
        .bg(if on { action() } else { raised() })
        .border_1()
        .border_color(if on { action() } else { border() })
        .flex_row()
        .items_center()
        .justify_start()
        .when(on, |s| s.justify_end())
        .focusable(true)
        .focus_visible(keyboard_focus)
        .role(AccessibilityRole::Switch)
        .label(if on {
            "已开启".to_owned()
        } else {
            "已关闭".to_owned()
        })
        .on_press(move || on_change(next))
        .child(
            view()
                .size(px(16.0))
                .rounded_full()
                .bg(if on { on_accent() } else { faint() }),
        )
        .into_element()
}

pub fn divider() -> AnyElement {
    view().w_full().h(px(1.0)).bg(line()).into_element()
}

pub fn toast_overlay() -> AnyElement {
    dynamic(move || {
        let Some(toast) = state::ui().get().toast else {
            return view().into_element();
        };
        let (fg, bg, border) = match toast.tone {
            ToastTone::Info => (info(), info_tint(), info().opacity(0.45)),
            ToastTone::Success => (success(), success_tint(), success().opacity(0.45)),
            ToastTone::Error => (danger(), danger_tint(), danger_border(0.32)),
            ToastTone::Demo => (accent(), demo_tint(), accent_border(0.32)),
        };
        view()
            .absolute()
            .top(px(116.0))
            .right(px(22.0))
            .max_w(px(380.0))
            .px(px(14.0))
            .py(px(11.0))
            .rounded(px(10.0))
            .bg(bg)
            .border_1()
            .border_color(border)
            .z_index(60)
            .focusable(true)
            .focus_visible(keyboard_focus)
            .role(AccessibilityRole::Button)
            .label(toast.text.clone())
            .on_press(state::clear_toast)
            .child(
                text(toast.text.clone())
                    .text_size(px(12.5))
                    .text_color(fg)
                    .line_height(nsh_core::LineHeight::Multiple(1.45))
                    .number_of_lines(3),
            )
            .into_element()
    })
}

pub fn time_text(seconds: f64) -> String {
    crate::model::format_time(seconds)
}
