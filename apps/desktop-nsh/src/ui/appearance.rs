use nsh_core::{
    element::KeyOptions, keymap::When, platform::Appearance, prelude::*, storage::Storage,
};

use crate::{
    state,
    ui::{
        icons::{Icon, icon},
        theme::*,
    },
};

const APPEARANCE_KEY: &str = "moontv.nsh.appearance.v1";

pub fn restore() -> bool {
    Storage::get_item(APPEARANCE_KEY).as_deref() == Some("light")
}

pub fn apply(light: bool) {
    set_color_scheme(if light {
        Appearance::Light
    } else {
        Appearance::Dark
    });
}

#[derive(Clone, Copy)]
pub struct AppearanceMenu {
    open: Signal<bool>,
    pub light: Signal<bool>,
    trigger: ElementRef,
}

impl AppearanceMenu {
    pub fn new() -> Self {
        let light = signal(restore());
        effect(move || apply(light.get()));
        Self {
            open: signal(false),
            light,
            trigger: element_ref(),
        }
    }

    #[cfg(moontv_trial_media)]
    pub fn is_open(self) -> bool {
        self.open.get()
    }
    pub fn close(self, restore_focus: bool) {
        self.open.set(false);
        if restore_focus {
            self.trigger.focus();
        }
    }

    fn select(self, light: bool) {
        self.light.set(light);
        let _ = Storage::set_item(APPEARANCE_KEY, if light { "light" } else { "dark" });
    }

    pub fn player_toggle(self) -> AnyElement {
        view()
            .window_drag(false)
            .w(px(96.0))
            .h(px(30.0))
            .rounded(px(7.0))
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .focusable(true)
            .focus_visible(keyboard_focus)
            .role(AccessibilityRole::Button)
            .label("切换播放页明暗外观")
            .hover(|s| s.bg(hover()))
            .on_press(move || self.select(!self.light.get_untracked()))
            .child(dynamic(move || {
                let light = self.light.get();
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(
                        if light { Icon::Moon } else { Icon::Sun },
                        15.0,
                        muted,
                    ))
                    .child(
                        text(if light {
                            "切到深色"
                        } else {
                            "切到浅色"
                        })
                        .text_size(px(13.0))
                        .text_color(text_color()),
                    )
            }))
            .into_element()
    }

    pub fn trigger(self) -> AnyElement {
        let trial = crate::visual_preview::modern_shell();
        if trial {
            return view()
                .element_ref(&self.trigger)
                .window_drag(false)
                .h(px(32.0))
                .px(px(12.0))
                .rounded_full()
                .border_1()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .focusable(true)
                .role(AccessibilityRole::Button)
                .label("外观")
                .accessibility_state(move || AccessibilityState {
                    expanded: Some(self.open.get()),
                    has_popup: true,
                    ..Default::default()
                })
                .focus_visible(|s| s.ring(px(2.0)).ring_color(preview_focus()))
                .bg(move || {
                    if self.open.get() {
                        if super::shell::home_hero_overlay() {
                            alpha(0xffffff, 0.28)
                        } else {
                            raised()
                        }
                    } else if super::shell::home_hero_overlay() {
                        alpha(0xffffff, 0.16)
                    } else {
                        raised()
                    }
                })
                .border_color(move || {
                    if super::shell::home_hero_overlay() {
                        alpha(0xffffff, 0.24)
                    } else {
                        border()
                    }
                })
                .hover(|s| {
                    s.bg(|| {
                        if super::shell::home_hero_overlay() {
                            alpha(0xffffff, 0.28)
                        } else {
                            hover()
                        }
                    })
                })
                .on_press(move || {
                    if self.open.get_untracked() {
                        self.close(true);
                    } else {
                        state::close_search_panel();
                        self.open.set(true);
                    }
                })
                .child(dynamic(move || {
                    icon(
                        if self.light.get() {
                            Icon::Sun
                        } else {
                            Icon::Moon
                        },
                        15.0,
                        move || {
                            if super::shell::home_hero_overlay() {
                                alpha(0xffffff, 0.96)
                            } else {
                                muted()
                            }
                        },
                    )
                }))
                .child(
                    text("外观")
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if super::shell::home_hero_overlay() {
                                alpha(0xffffff, 0.96)
                            } else {
                                text_color()
                            }
                        }),
                )
                .child(dynamic(move || {
                    icon(
                        if self.open.get() {
                            Icon::ChevronUp
                        } else {
                            Icon::ChevronDown
                        },
                        12.0,
                        move || {
                            if super::shell::home_hero_overlay() {
                                alpha(0xffffff, 0.85)
                            } else {
                                muted()
                            }
                        },
                    )
                }))
                .into_element();
        }
        view()
            .element_ref(&self.trigger)
            .window_drag(false)
            .w(px(96.0))
            .h(px(30.0))
            .rounded(px(7.0))
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .focusable(true)
            .role(AccessibilityRole::Button)
            .label("外观")
            .accessibility_state(move || AccessibilityState {
                expanded: Some(self.open.get()),
                has_popup: true,
                ..Default::default()
            })
            .focus_visible(|s| s.ring(px(2.0)).ring_color(preview_focus()))
            .hover(|s| s.bg(hover()))
            .style_when(move || self.open.get(), |s| s.bg(raised()))
            .on_press(move || {
                if self.open.get_untracked() {
                    self.close(true);
                } else {
                    state::close_search_panel();
                    self.open.set(true);
                }
            })
            .child(dynamic(move || {
                icon(
                    if self.light.get() {
                        Icon::Sun
                    } else {
                        Icon::Moon
                    },
                    16.0,
                    muted,
                )
            }))
            .child(text("外观").text_size(px(13.0)).text_color(text_color()))
            .child(dynamic(move || {
                icon(
                    if self.open.get() {
                        Icon::ChevronUp
                    } else {
                        Icon::ChevronDown
                    },
                    13.0,
                    muted,
                )
            }))
            .into_element()
    }

    pub fn overlay(self) -> AnyElement {
        dynamic(move || {
            if !self.open.get() || state::route() == state::Route::Player {
                return view().into_element();
            }
            theme_overlay(self).into_element()
        })
        .into_element()
    }
}

fn theme_overlay(menu: AppearanceMenu) -> impl IntoElement {
    let light_ref = element_ref();
    let dark_ref = element_ref();
    let focus_light = signal(menu.light.get_untracked());
    let focus_row = move |light: bool| {
        if light {
            light_ref.focus()
        } else {
            dark_ref.focus()
        }
    };
    set_timeout(std::time::Duration::ZERO, move || {
        focus_row(focus_light.get())
    });
    let keys = KeyOptions {
        when: When::Always,
        for_focus: true,
        ..Default::default()
    };
    for key in ["up", "down"] {
        on_key_with(key, keys, move |_| focus_row(!focus_light.get()));
    }
    on_key_with("escape", keys, move |_| menu.close(true));
    on_key_with(
        "tab",
        KeyOptions {
            pass_through: true,
            ..keys
        },
        move |_| menu.close(true),
    );
    on_key_with(
        "shift+tab",
        KeyOptions {
            pass_through: true,
            ..keys
        },
        move |_| menu.close(true),
    );
    let animate = crate::visual_preview::motion_enabled();
    let revealed = signal(!animate);
    if animate {
        set_timeout(std::time::Duration::from_millis(16), move || {
            revealed.set(true)
        });
    }
    view()
        .absolute()
        .inset_0()
        .z_index(95)
        .pointer_events(PointerEvents::None)
        .child(
            view()
                .absolute()
                .top(px(topbar_height()))
                .bottom(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .pointer_events(PointerEvents::Auto)
                .on_press(move || menu.close(true)),
        )
        .child(
            view()
                .absolute()
                .top(px(topbar_height() + 6.0))
                .right(px(216.0))
                .w(px(192.0))
                .pointer_events(PointerEvents::Auto)
                .opacity(move || if revealed.get() { 1.0_f32 } else { 0.0_f32 })
                .translate_y(move || px(if revealed.get() { 0.0 } else { -6.0 }))
                .transition_all()
                .duration(|| {
                    if crate::visual_preview::motion_enabled() {
                        150.0_f32
                    } else {
                        0.0_f32
                    }
                })
                .ease_out()
                .p(px(8.0))
                .gap(px(4.0))
                .rounded(px(11.0))
                .bg(surface())
                .border_1()
                .border_color(line())
                .children([true, false].into_iter().map(|light| {
                    let name = if light { "浅色" } else { "深色" };
                    let current = move || menu.light.get() == light;
                    view()
                        .element_ref(if light { &light_ref } else { &dark_ref })
                        .h(px(38.0))
                        .px(px(10.0))
                        .rounded(px(6.0))
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .focusable(true)
                        .role(AccessibilityRole::Button)
                        .label(name)
                        .accessibility_state(move || AccessibilityState {
                            selected: current(),
                            ..Default::default()
                        })
                        .on_focus(move || focus_light.set(light))
                        .hover(|s| s.bg(hover()))
                        .style_when(current, |s| s.bg(selected()))
                        .focus_visible(|s| s.ring(px(2.0)).ring_inset().ring_color(preview_focus()))
                        .on_press(move || {
                            menu.select(light);
                            menu.close(true);
                        })
                        .child(icon(
                            if light { Icon::Sun } else { Icon::Moon },
                            16.0,
                            move || if current() { accent() } else { muted() },
                        ))
                        .child(
                            text(name).flex_1().text_size(px(14.0)).text_color(move || {
                                if current() { accent() } else { text_color() }
                            }),
                        )
                        .child(when(current, || icon(Icon::Check, 16.0, accent)))
                        .into_element()
                })),
        )
}
