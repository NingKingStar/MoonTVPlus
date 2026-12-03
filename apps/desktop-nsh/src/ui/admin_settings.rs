use super::*;
use crate::admin::{self, DisplayField};
use std::collections::BTreeMap;

pub fn page() -> AnyElement {
    let lifecycle = Owner::current();
    let group = signal("SiteConfig".to_string());
    let rows = signal(BTreeMap::<String, DisplayField>::new());
    let filter = signal(String::new());
    let chosen = signal(None::<usize>);
    let draft = signal(String::new());
    let busy = signal(false);
    let message = signal(String::new());
    let load = move |target: &str| {
        if busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        let target = target.to_owned();
        group.set(target.clone());
        chosen.set(None);
        draft.set(String::new());
        rows.set(Default::default());
        busy.set(true);
        message.set("正在读取配置…".into());
        lifecycle.run(|| {
            spawn(async move {
                let reply = admin::display_group(&owner.base, &owner.token, &target).await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                busy.set(false);
                match reply {
                    Ok(data) => {
                        rows.set(data);
                        message.set(String::new())
                    }
                    Err(e) => message.set(e.message()),
                }
            })
        });
    };
    let save = move || {
        if busy.get_untracked() {
            return;
        }
        let Some(index) = chosen.get_untracked() else {
            return;
        };
        let f = &admin::fields()[index];
        let Some(origin) = rows.get_untracked().get(&f.key).cloned() else {
            return;
        };
        let value = draft.get_untracked();
        let owner = state::session().get_untracked();
        busy.set(true);
        lifecycle.run(|| {
            spawn(async move {
                let reply =
                    admin::set_field(&owner.base, &owner.token, f, &value, &origin.fingerprint)
                        .await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                busy.set(false);
                match reply {
                    Ok(()) => {
                        load(&f.group);
                        state::toast(format!("已保存并回读 · {}", f.label), ToastTone::Success)
                    }
                    Err(e) => message.set(e.message()),
                }
            })
        });
    };
    load("SiteConfig");
    page_scroll(
        view()
            .gap(px(10.0))
            .child(page_head(
                "实例配置",
                "字段修改后由当前实例保存",
                vec![button("返回管理", Btn::Ghost, state::back)],
            ))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(5.0))
                    .children(
                        [
                            ("SiteConfig", "站点"),
                            ("ThemeConfig", "网页主题"),
                            ("AIConfig", "AI"),
                            ("EmailConfig", "邮件"),
                            ("TelegramConfig", "Telegram"),
                        ]
                        .into_iter()
                        .map(|(key, name)| {
                            button_enabled(
                                name,
                                if group.get() == key {
                                    Btn::Primary
                                } else {
                                    Btn::Secondary
                                },
                                move || busy.get(),
                                move || load(key),
                            )
                        }),
                    )
                    .into_element()
            }))
            .child(text(move || message.get()).text_color(muted()))
            .child(dynamic(move || integration_controls(&group.get())))
            .child(dynamic(move || {
                let Some(i) = chosen.get() else {
                    return view().into_element();
                };
                let f = &admin::fields()[i];
                let choices = if f.kind == "bool" {
                    vec!["true".to_string(), "false".into()]
                } else {
                    f.options.clone()
                };
                let editor = if choices.is_empty() {
                    let multiline = f.kind == "list"
                        || [
                            "Announcement",
                            "customCSS",
                            "SystemPrompt",
                            "AnalyticsCustomScript",
                            "CustomAdFilterCode",
                        ]
                        .contains(&f.key.as_str());
                    input()
                        .value(move || draft.get())
                        .on_change(move |s: &str| draft.set(s.into()))
                        .masked(f.kind == "secret")
                        .multiline(multiline)
                        .placeholder(if f.kind == "secret" {
                            "输入替换值，保存空值会清空"
                        } else if f.kind == "list" {
                            "每行填写一项"
                        } else {
                            "输入新值"
                        })
                        .h(px(if multiline { 100.0 } else { 38.0 }))
                        .px(px(8.0))
                        .text_color(text_color())
                        .bg(raised())
                        .focus_visible(keyboard_focus)
                        .into_element()
                } else {
                    dynamic(move || {
                        view()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(5.0))
                            .children(choices.iter().map(|option| {
                                let v = option.clone();
                                button(
                                    match v.as_str() {
                                        "true" => "启用",
                                        "false" => "关闭",
                                        s => s,
                                    }
                                    .to_owned(),
                                    if draft.get() == v {
                                        Btn::Primary
                                    } else {
                                        Btn::Secondary
                                    },
                                    move || draft.set(v.clone()),
                                )
                            }))
                            .into_element()
                    })
                };
                view()
                    .gap(px(7.0))
                    .p(px(10.0))
                    .bg(surface())
                    .child(text(format!("{} · {}", f.label, f.key)).text_color(text_color()))
                    .child(editor)
                    .child(
                        view()
                            .flex_row()
                            .gap(px(6.0))
                            .child(button_enabled(
                                "保存此字段",
                                Btn::Primary,
                                move || busy.get(),
                                save,
                            ))
                            .child(button_enabled(
                                "取消",
                                Btn::Ghost,
                                move || busy.get(),
                                move || {
                                    chosen.set(None);
                                    draft.set(String::new());
                                },
                            )),
                    )
                    .into_element()
            }))
            .child(field(
                "查找设置",
                filter,
                "字段名称或说明",
                false,
                |_| {},
                || {},
            ))
            .child(button_enabled(
                "刷新配置",
                Btn::Ghost,
                move || busy.get(),
                move || load(&group.get_untracked()),
            ))
            .child(dynamic(move || {
                let group = group.get();
                let q = filter.get().to_lowercase();
                let values = rows.get();
                view()
                    .gap(px(4.0))
                    .children(
                        admin::fields()
                            .iter()
                            .enumerate()
                            .filter(|(_, f)| {
                                f.group == group
                                    && (f.key.to_lowercase().contains(&q)
                                        || f.label.to_lowercase().contains(&q))
                            })
                            .filter_map(|(i, f)| {
                                let item = values.get(&f.key)?;
                                let value = item.value.clone();
                                let readonly = f.key == "cacheVersion";
                                Some(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .p(px(7.0))
                                        .bg(surface())
                                        .child(
                                            view()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .child(
                                                    text(f.label.clone()).text_color(text_color()),
                                                )
                                                .child(
                                                    text(f.key.clone())
                                                        .text_size(px(11.0))
                                                        .text_color(muted()),
                                                ),
                                        )
                                        .child(
                                            text(if value.is_empty() {
                                                "未设置".into()
                                            } else {
                                                value.clone()
                                            })
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .number_of_lines(1)
                                            .text_color(muted()),
                                        )
                                        .children((!readonly).then(|| {
                                            button_enabled(
                                                "编辑",
                                                Btn::Ghost,
                                                move || busy.get(),
                                                move || {
                                                    draft.set(if f.kind == "secret" {
                                                        String::new()
                                                    } else {
                                                        value.clone()
                                                    });
                                                    chosen.set(Some(i));
                                                },
                                            )
                                        }))
                                        .into_element(),
                                )
                            }),
                    )
                    .into_element()
            })),
    )
}

fn integration_controls(group: &str) -> AnyElement {
    let (group, label, hint, action) = match group {
        "EmailConfig" => (
            "EmailConfig",
            "收件邮箱",
            "name@example.com",
            "发送测试邮件",
        ),
        "TelegramConfig" => ("TelegramConfig", "接收会话", "Chat ID", "发送测试消息"),
        "SiteConfig" => ("SiteConfig", "OIDC 签发者", "https://", "发现登录端点"),
        _ => return view().into_element(),
    };
    let dest = signal(String::new());
    let busy = signal(false);
    let note = signal(String::new());
    let draft = signal(None::<admin::Discovery>);
    let lifecycle = Owner::current();
    let run = move |task: &'static str| {
        if busy.get_untracked() {
            return;
        }
        let target = dest.get_untracked();
        let preview = draft.get_untracked();
        let s = state::session().get_untracked();
        busy.set(true);
        note.set("正在联系实例…".into());
        lifecycle.run(|| {
            spawn(async move {
                let result = match task {
                    "发现登录端点" => {
                        admin::discover(&s.base, &s.token, &target).await.map(Some)
                    }
                    "保存发现结果" => match preview {
                        Some(d) => admin::apply_discovery(&s.base, &s.token, &d)
                            .await
                            .map(|()| None),
                        None => Err(crate::api_transport::ApiError::BadResponse(
                            "请先发现端点".into(),
                        )),
                    },
                    "注册当前实例 Webhook" => admin::register_webhook(&s.base, &s.token)
                        .await
                        .map(|()| None),
                    _ => admin::test_delivery(&s.base, &s.token, group, &target)
                        .await
                        .map(|()| None),
                };
                if state::session().get_untracked().generation != s.generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(Some(d)) if dest.get_untracked() == target => {
                        draft.set(Some(d));
                        note.set("请核对签发者及三个端点".into());
                    }
                    Ok(Some(_)) => note.set("输入已更新，请重新发现".into()),
                    Ok(None) => {
                        note.set(format!("{task} · 实例已确认"));
                        draft.set(None);
                    }
                    Err(e) => note.set(e.message()),
                }
            })
        });
    };
    let mut card = view()
        .gap(px(6.))
        .p(px(10.))
        .bg(surface())
        .child(field(
            label,
            dest,
            hint,
            false,
            move |_| draft.set(None),
            || {},
        ))
        .child(button_enabled(
            action,
            Btn::Secondary,
            move || busy.get() || dest.get().trim().is_empty(),
            move || run(action),
        ));
    if group == "TelegramConfig" {
        card = card.child(button_enabled(
            "注册当前实例 Webhook",
            Btn::Secondary,
            move || busy.get(),
            move || run("注册当前实例 Webhook"),
        ));
    }
    card.child(dynamic(move || {
        let Some(d) = draft.get() else {
            return view().into_element();
        };
        view()
            .gap(px(4.))
            .children(d.endpoints.iter().map(|(k, v)| {
                text(format!("{k} · {v}"))
                    .text_color(text_color())
                    .into_element()
            }))
            .child(button_enabled(
                "确认并保存这组端点",
                Btn::Primary,
                move || busy.get(),
                move || run("保存发现结果"),
            ))
            .into_element()
    }))
    .child(text(move || note.get()).text_color(muted()))
    .into_element()
}
