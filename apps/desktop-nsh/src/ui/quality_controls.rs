use super::*;
use crate::quality;
use nsh_core::storage::Storage;

pub fn controls() -> AnyElement {
    menu(None)
}

pub fn menu(close: Option<Signal<bool>>) -> AnyElement {
    let owner = Owner::current();
    let rows = signal(Vec::<quality::Variant>::new());
    let busy = signal(false);
    let message = signal(String::new());
    let settings_key = format!(
        "moontv.nsh.video-bandwidth.{}",
        state::session().get_untracked().profile
    );
    let key = signal(settings_key);
    let read = move || {
        if busy.get_untracked() {
            return;
        }
        let p = state::player().get_untracked();
        let Some(item) = p.current() else { return };
        let source = item.url.clone();
        let token = p.load_token;
        busy.set(true);
        message.set("正在读取主清单…".into());
        owner.run(|| {
            spawn(async move {
                let result = quality::inspect(source).await;
                if state::player().get_untracked().load_token != token {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(v) => {
                        message.set(if v.is_empty() {
                            "媒体没有公开可选档位".into()
                        } else {
                            format!("{} 个真实档位", v.len())
                        });
                        rows.set(v);
                    }
                    Err(e) => message.set(e),
                }
            })
        });
    };
    let media = computed(|| state::player().get().load_token);
    effect(move || {
        let _ = media.get();
        rows.set(Vec::new());
        busy.set(false);
        message.set(String::new());
        if close.is_some() {
            read();
        }
    });
    let selected = computed(|| {
        let p = state::player().get();
        p.quality
            .as_ref()
            .filter(|(id, _, _)| *id == p.load_token)
            .map(|(_, name, _)| name.clone())
            .unwrap_or_else(|| "自动".into())
    });
    view()
        .gap(px(5.0))
        .children(
            close
                .is_none()
                .then(|| button_enabled("查看清晰度", Btn::Secondary, move || busy.get(), read)),
        )
        .child(text(move || message.get()).text_color(muted()))
        .child(dynamic(move || {
            let mut buttons = Vec::new();
            let variants = rows.get();
            if !variants.is_empty() {
                buttons.push(button(
                    "自动",
                    if selected.get() == "自动" {
                        Btn::Primary
                    } else {
                        Btn::Secondary
                    },
                    move || {
                        if let Some(open) = close {
                            open.set(false);
                        }
                        let _ = Storage::set_item(key.get_untracked(), "".to_string());
                        if selected.get_untracked() != "自动" {
                            state::switch_quality(None);
                        }
                    },
                ));
                let saved =
                    Storage::get_item(&key.get_untracked()).and_then(|v| v.parse::<u64>().ok());
                for v in variants {
                    let active = selected.get() == v.label;
                    let label = if saved == Some(v.bandwidth) && !active {
                        format!("{} · 上次选择", v.label)
                    } else {
                        v.label.clone()
                    };
                    buttons.push(button(
                        label,
                        if active { Btn::Primary } else { Btn::Secondary },
                        move || {
                            if let Some(open) = close {
                                open.set(false);
                            }
                            if active {
                                return;
                            }
                            let _ = Storage::set_item(key.get_untracked(), v.bandwidth.to_string());
                            state::switch_quality(Some(&v));
                        },
                    ));
                }
            }
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(5.0))
                .children(buttons)
                .into_element()
        }))
        .into_element()
}

#[cfg(moontv_trial_media)]
pub fn super_resolution() -> AnyElement {
    let status = signal(crate::anime4k::status());
    set_interval(std::time::Duration::from_secs(1), move || {
        let next = crate::anime4k::status();
        if next != status.get_untracked() {
            status.set(next);
        }
    });
    view()
        .gap(px(5.0))
        .child(text("Anime4K 动画超分").text_color(text_color()))
        .child(dynamic(move || {
            let selected = state::settings().get().anime4k_scale;
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .children(
                    [
                        (0, "原画"),
                        (150, "1.5×"),
                        (200, "2×"),
                        (300, "3×"),
                        (400, "4×"),
                    ]
                    .into_iter()
                    .map(|(scale, label)| {
                        button(
                            label,
                            if selected == scale {
                                Btn::Primary
                            } else {
                                Btn::Secondary
                            },
                            move || {
                                state::update_settings(|s| s.anime4k_scale = scale);
                                crate::anime4k::apply(
                                    &state::player().get_untracked().url(),
                                    scale,
                                );
                            },
                        )
                    }),
                )
                .into_element()
        }))
        .child(dynamic(move || note(status.get())))
        .into_element()
}
