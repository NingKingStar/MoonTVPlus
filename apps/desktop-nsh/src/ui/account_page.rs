use super::*;
use nsh_core::storage::Storage;

fn report(error: crate::api::ApiError) {
    if error.is_auth() {
        state::session_expired()
    } else {
        state::toast(error.message(), ToastTone::Error)
    }
}

pub fn page() -> AnyElement {
    page_scroll(
        view()
            .gap(px(14.0))
            .child(page_head(
                "账号安全与通知",
                "管理当前实例的账号",
                vec![button("返回", Btn::Ghost, state::back)],
            ))
            .child(email_panel())
            .child(password_panel())
            .child(telegram_panel())
            .child(devices_panel(None)),
    )
}

fn email_panel() -> AnyElement {
    let lifecycle = Owner::current();
    use crate::account::{self, EmailSettings};
    let address = signal(String::new());
    let enabled = signal(false);
    let ready = signal(false);
    let busy = signal(false);
    let update = move |save: bool| {
        if busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        let draft = EmailSettings {
            email: address.get_untracked().trim().into(),
            email_notifications: enabled.get_untracked(),
        };
        if save && draft.email.is_empty() && draft.email_notifications {
            state::toast("请先填写接收邮箱", ToastTone::Error);
            return;
        }
        busy.set(true);
        lifecycle.run(|| {
            spawn(async move {
                let result = if save {
                    account::save_email(&owner.base, &owner.token, &draft).await
                } else {
                    account::email_settings(&owner.base, &owner.token).await
                };
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(value) => {
                        if save && value != draft {
                            state::toast(
                                "实例返回的设置与提交值不同，已显示实际值",
                                ToastTone::Info,
                            );
                        } else if save {
                            state::toast("通知偏好已保存", ToastTone::Success);
                        }
                        address.set(value.email);
                        enabled.set(value.email_notifications);
                        ready.set(true);
                    }
                    Err(e) => report(e),
                }
            })
        });
    };
    update(false);
    panel(
        "邮件通知",
        "接收地址与开关保存在当前实例。",
        dynamic(move || {
            if busy.get() {
                return text("正在同步…").text_color(muted()).into_element();
            }
            if !ready.get() {
                return button("重新读取邮箱设置", Btn::Secondary, move || {
                    update(false)
                });
            }
            view()
                .gap(px(8.0))
                .child(field(
                    "接收邮箱",
                    address,
                    "邮箱地址",
                    false,
                    |_| {},
                    move || update(true),
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(text("接收邮件通知").text_color(text_color()))
                        .child(dynamic(move || {
                            switch(enabled.get(), move |v| enabled.set(v))
                        })),
                )
                .child(button("保存邮件设置", Btn::Secondary, move || {
                    update(true)
                }))
                .into_element()
        }),
    )
}

fn password_panel() -> AnyElement {
    let lifecycle = Owner::current();
    let password = signal(String::new());
    let repeat = signal(String::new());
    let busy = signal(false);
    let submit = move || {
        if busy.get_untracked() {
            return;
        }
        let new_password = password.get_untracked();
        if new_password.is_empty() || new_password != repeat.get_untracked() {
            state::toast("请输入并确认相同的新密码", ToastTone::Error);
            return;
        }
        let owner = state::session().get_untracked();
        busy.set(true);
        lifecycle.run(|| {
            spawn(async move {
                let result =
                    crate::account::change_password(&owner.base, &owner.token, &new_password).await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(()) => {
                        password.set(String::new());
                        repeat.set(String::new());
                        state::toast("密码已更新", ToastTone::Success);
                    }
                    Err(e) => report(e),
                }
            })
        });
    };
    panel(
        "修改密码",
        "实例将撤销其他设备的会话；站长密码由实例管理员维护。",
        view()
            .gap(px(8.0))
            .child(field("新密码", password, "输入新密码", true, |_| {}, || {}))
            .child(field(
                "确认新密码",
                repeat,
                "再次输入",
                true,
                |_| {},
                submit,
            ))
            .child(button_enabled(
                "确认修改密码",
                Btn::Secondary,
                move || busy.get(),
                submit,
            )),
    )
}

pub fn managed_devices(name: String) -> AnyElement {
    page_scroll(
        view()
            .gap(px(10.0))
            .child(page_head(
                format!("登录设备 · {name}"),
                "仅管理所选账号",
                vec![button("返回管理", Btn::Ghost, state::back)],
            ))
            .child(devices_panel(Some(name))),
    )
}
fn device_alias(profile: &str, device: &str, alias: Option<String>) -> AnyElement {
    // The session id itself is never persisted, even in the storage key.
    use ring::digest::{SHA256, digest};
    let fingerprint = digest(&SHA256, format!("{profile}\0{device}").as_bytes());
    let key = stored(format!(
        "moontv.device-alias.{}",
        fingerprint
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    ));
    let device = stored(device.to_owned());
    let remote = alias.is_some();
    let local = Storage::get_item(&key.get()).unwrap_or_default();
    let name = signal(alias.filter(|s| !s.is_empty()).unwrap_or(local));
    let busy = signal(false);
    let lifecycle = Owner::current();
    let draft = signal(String::new());
    let editing = signal(false);
    let save = move || {
        let next = draft.get_untracked().trim().to_owned();
        if next.chars().count() > 40 {
            state::toast("设备备注最多 40 个字".to_owned(), ToastTone::Error);
            return;
        }
        if busy.get_untracked() {
            return;
        }
        if remote {
            let owner = state::session().get_untracked();
            busy.set(true);
            lifecycle.run(|| {
                spawn(async move {
                    let result = crate::account::rename_device(
                        &owner.base,
                        &owner.token,
                        &device.get(),
                        &next,
                    )
                    .await;
                    if state::session().get_untracked().generation != owner.generation {
                        return;
                    }
                    busy.set(false);
                    match result {
                        Ok(()) => {
                            let _ = Storage::set_item(key.get(), "");
                            name.set(next);
                            editing.set(false);
                        }
                        Err(error) => state::toast(error.message(), ToastTone::Error),
                    }
                })
            });
            return;
        }
        if Storage::set_item(key.get(), &next).is_err() {
            state::toast("本机设备备注保存失败".to_owned(), ToastTone::Error);
            return;
        }
        name.set(next);
        editing.set(false);
    };
    dynamic(move || {
        if editing.get() {
            view()
                .gap(px(6.))
                .child(field(
                    "设备备注",
                    draft,
                    if remote {
                        "同账号设备可见"
                    } else {
                        "仅本机显示"
                    },
                    false,
                    |_| {},
                    save,
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.))
                        .child(button_enabled(
                            "保存备注",
                            Btn::Primary,
                            move || busy.get(),
                            save,
                        ))
                        .child(button("取消", Btn::Ghost, move || editing.set(false))),
                )
                .into_element()
        } else {
            let label = name.get();
            button(
                if label.is_empty() {
                    if remote {
                        "添加设备备注".into()
                    } else {
                        "添加本机备注".into()
                    }
                } else {
                    format!("备注 · {label}")
                },
                Btn::Ghost,
                move || {
                    draft.set(name.get_untracked());
                    editing.set(true);
                },
            )
        }
    })
    .into_element()
}
fn devices_panel(target: Option<String>) -> AnyElement {
    let lifecycle = Owner::current();
    let target = stored(target);
    let rows = signal(Vec::<crate::account::Device>::new());
    let busy = signal(false);
    let ready = signal(false);
    let confirm = signal(None::<String>);
    let load = move |id: Option<String>| {
        if busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        busy.set(true);
        confirm.set(None);
        lifecycle.run(|| {
            spawn(async move {
                let result = async {
                    if let Some(name) = target.get() {
                        return crate::account::managed_devices(
                            &owner.base,
                            &owner.token,
                            &name,
                            id.as_deref(),
                        )
                        .await;
                    }
                    if let Some(id) = id {
                        crate::account::revoke_device(&owner.base, &owner.token, &id).await?;
                    }
                    crate::account::devices(&owner.base, &owner.token).await
                }
                .await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(devices) => {
                        rows.set(devices);
                        ready.set(true);
                    }
                    Err(e) if target.get().is_some() => state::toast(e.message(), ToastTone::Error),
                    Err(e) => report(e),
                }
            })
        });
    };
    load(None);
    panel(
        "登录设备",
        "撤销后，该设备需要重新登录。",
        view()
            .gap(px(8.0))
            .child(button_enabled(
                "刷新设备",
                Btn::Secondary,
                move || busy.get(),
                move || load(None),
            ))
            .child(dynamic(move || {
                let devices = rows.get();
                if busy.get() {
                    return text("正在同步…").text_color(muted()).into_element();
                }
                if devices.is_empty() {
                    return text(if ready.get() {
                        "实例未列出在线设备"
                    } else {
                        "设备列表尚未取得"
                    })
                    .text_color(muted())
                    .into_element();
                }
                view()
                    .gap(px(8.0))
                    .children(devices.into_iter().map(|device| {
                        let confirmed = confirm.get().as_ref() == Some(&device.token_id);
                        view()
                            .gap(px(4.0))
                            .child(
                                text(device.device_info)
                                    .text_color(text_color())
                                    .number_of_lines(2),
                            )
                            .children(target.get().is_none().then(|| {
                                let owner = state::session().get_untracked();
                                device_alias(
                                    &format!("{}\0{}", owner.base, owner.username),
                                    &device.token_id,
                                    device.alias.clone(),
                                )
                            }))
                            .child(
                                text(format!("最近使用 · {}", relative_time(device.last_used)))
                                    .text_color(muted()),
                            )
                            .child(if device.is_current {
                                chip("当前设备", accent(), raised())
                            } else {
                                view()
                                    .flex_row()
                                    .gap(px(8.0))
                                    .child(button(
                                        if confirmed {
                                            "确认撤销设备"
                                        } else {
                                            "撤销"
                                        },
                                        Btn::Danger,
                                        move || {
                                            if confirmed {
                                                load(Some(device.token_id.clone()));
                                            } else {
                                                confirm.set(Some(device.token_id.clone()));
                                            }
                                        },
                                    ))
                                    .children(confirmed.then(|| {
                                        button("取消", Btn::Ghost, move || confirm.set(None))
                                    }))
                                    .into_element()
                            })
                            .into_element()
                    }))
                    .into_element()
            })),
    )
}
pub fn registration(base: String) -> AnyElement {
    let lifecycle = Owner::current();
    let username = signal(String::new());
    let password = signal(String::new());
    let repeat = signal(String::new());
    let invite = signal(String::new());
    let busy = signal(false);
    let status = signal(String::new());
    let instance = stored(base.clone());
    let submit = move || {
        if busy.get_untracked() {
            return;
        }
        let user = username.get_untracked().trim().to_owned();
        let pass = password.get_untracked();
        if pass != repeat.get_untracked() {
            status.set("两次输入的密码不同".into());
            return;
        }
        let code = invite.get_untracked();
        let session = state::session().get_untracked();
        let base = instance.get();
        busy.set(true);
        status.set("正在向实例提交注册…".into());
        lifecycle.run(|| {
            spawn(async move {
                let result = crate::account::register(&base, &user, &pass, &code).await;
                if state::session().get_untracked().generation != session.generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(()) => {
                        state::connect_draft().set(state::ConnectDraft {
                            instance: base,
                            username: user,
                            password: String::new(),
                        });
                        state::back();
                        state::toast("注册成功，请使用新账号登录", ToastTone::Success);
                    }
                    Err(e) => status.set(e.message()),
                }
            })
        });
    };
    page_scroll(
        view()
            .gap(px(14.0))
            .child(crate::ui::site_art::banner("register"))
            .child(page_head(
                "注册账号",
                base,
                vec![button_enabled(
                    "返回",
                    Btn::Ghost,
                    move || busy.get(),
                    state::back,
                )],
            ))
            .child(button("在实例网页注册", Btn::Secondary, move || {
                let url = crate::model::api_url(&instance.get(), "register");
                let _answer = nsh_core::element::open_url(url);
            }))
            .child(field(
                "用户名",
                username,
                "字母、数字或下划线",
                false,
                |_| {},
                || {},
            ))
            .child(field(
                "密码",
                password,
                "至少 6 个字符",
                true,
                |_| {},
                || {},
            ))
            .child(field("确认密码", repeat, "再次输入", true, |_| {}, || {}))
            .child(field(
                "邀请码",
                invite,
                "按实例要求填写",
                false,
                |_| {},
                submit,
            ))
            .child(text(move || status.get()).text_color(muted()))
            .child(button_enabled(
                "提交注册",
                Btn::Primary,
                move || busy.get(),
                submit,
            )),
    )
}

pub fn scan_login(base: String, telegram: bool) -> AnyElement {
    use crate::account::{self, Challenge, LoginStatus};
    let lifecycle = Owner::current();
    let base = stored(base);
    let challenge = signal(None::<Challenge>);
    let busy = signal(false);
    let message = signal(String::new());
    let generation = state::session().get_untracked().generation;
    let cancel = std::rc::Rc::new(std::cell::RefCell::new(None::<Challenge>));
    let pending = cancel.clone();
    let endpoint = base.get();
    nsh_core::element::cleanup(move || {
        if let Some(c) = pending.borrow_mut().take() {
            state::spawn_global(async move {
                let _ = account::cancel_challenge(&endpoint, &c).await;
            });
        }
    });
    let pending = stored(cancel.clone());
    let begin = move || {
        if busy.get_untracked() || challenge.get_untracked().is_some() {
            return;
        }
        busy.set(true);
        message.set("正在向实例申请登录…".into());
        lifecycle.run(|| {
            spawn(async move {
                let reply = account::create_challenge(&base.get(), telegram).await;
                if state::session().get_untracked().generation != generation {
                    return;
                }
                busy.set(false);
                match reply {
                    Ok(c) => {
                        pending.get().replace(Some(c.clone()));
                        challenge.set(Some(c));
                        message.set("等待确认登录".into());
                    }
                    Err(e) => message.set(e.message()),
                }
            })
        });
    };
    begin();
    set_interval(std::time::Duration::from_secs(2), move || {
        if busy.get_untracked() {
            return;
        }
        let Some(c) = challenge.get_untracked() else {
            return;
        };
        if c.expires <= crate::api_transport::now_ms() {
            challenge.set(None);
            pending.get().take();
            message.set("登录请求已过期".into());
            return;
        }
        busy.set(true);
        lifecycle.run(|| {
            spawn(async move {
                let result = account::poll_challenge(&base.get(), &c).await;
                if state::session().get_untracked().generation != generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(LoginStatus::Waiting(scanned)) => message.set(
                        if scanned {
                            "已扫码，请在授权设备上确认"
                        } else {
                            "等待确认登录"
                        }
                        .into(),
                    ),
                    Ok(LoginStatus::Ended) => {
                        pending.get().take();
                        challenge.set(None);
                        message.set("登录请求已结束，请重新获取".into());
                    }
                    Ok(LoginStatus::Confirmed(login)) => {
                        pending.get().take();
                        crate::api_transport::install(&base.get(), &login.token, &login.storage);
                        state::begin_real_session(
                            base.get(),
                            login.username,
                            login.token,
                            login.server_downloads,
                            login.tv_mode,
                            login.chat,
                        );
                    }
                    Err(e) => message.set(e.message()),
                }
            })
        });
    });
    page_scroll(
        view()
            .gap(px(12.0))
            .child(page_head(
                if telegram {
                    "Telegram 登录"
                } else {
                    "扫码登录"
                },
                base.get(),
                vec![button("取消并返回", Btn::Ghost, state::back)],
            ))
            .child(text(move || message.get()).text_color(muted()))
            .child(dynamic(move || {
                let Some(c) = challenge.get() else {
                    return button_enabled("重新获取", Btn::Primary, move || busy.get(), begin);
                };
                let qr = crate::model::api_url(
                    &base.get(),
                    &format!(
                        "api/auth/qr/image?data={}",
                        crate::model::encode_query(&c.link)
                    ),
                );
                let link = c.link.clone();
                view()
                    .gap(px(10.0))
                    .items_start()
                    .child(nsh_core::element::svg(qr).size(px(228.0)).bg(rgb(0xffffff)))
                    .child(
                        text(if telegram {
                            "使用 Telegram 扫码或打开链接，在机器人中确认。"
                        } else {
                            "扫码或打开下方授权页，使用实例支持的账号登录并确认。若身份提供方登录后回到首页，再次打开授权页即可。"
                        })
                        .text_color(text_color()),
                    )
                    .child(button("打开授权页面", Btn::Secondary, move || {
                        let _answer = nsh_core::element::open_url(link.clone());
                    }))
                    .into_element()
            })),
    )
}

fn telegram_panel() -> AnyElement {
    use crate::account::{BindingCode, BotSettings};
    let config = signal(BotSettings::default());
    let code = signal(None::<BindingCode>);
    let busy = signal(false);
    let message = signal(String::new());
    let lifecycle = Owner::current();
    let load = move |create: bool| {
        if busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        busy.set(true);
        lifecycle.run(|| {
            spawn(async move {
                let result = async {
                    let s = crate::account::bot_settings(&owner.base, &owner.token).await?;
                    let c = if create && s.enabled && s.binding.is_none() {
                        Some(crate::account::binding_code(&owner.base, &owner.token).await?)
                    } else {
                        None
                    };
                    Ok::<_, crate::api::ApiError>((s, c))
                }
                .await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok((s, c)) => {
                        if create || s.binding.is_some() || !s.enabled {
                            code.set(c);
                        }
                        config.set(s);
                        message.set(String::new());
                    }
                    Err(e) => message.set(e.message()),
                }
            })
        });
    };
    let confirm_unbind = signal(false);
    let manage = move |preference: Option<bool>| {
        if busy.get_untracked() {
            return;
        }
        let owner = state::session().get_untracked();
        busy.set(true);
        confirm_unbind.set(false);
        lifecycle.run(|| {
            spawn(async move {
                let result =
                    crate::account::manage_binding(&owner.base, &owner.token, preference).await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(()) => load(false),
                    Err(err) => message.set(err.message()),
                }
            })
        });
    };
    load(false);
    set_interval(std::time::Duration::from_secs(5), move || {
        if let Some(c) = code.get_untracked() {
            if c.expires_at <= crate::api_transport::now_ms() {
                code.set(None);
                message.set("绑定码已过期，可重新生成".into());
            } else {
                load(false);
            }
        }
    });
    panel(
        "Telegram 通知",
        "绑定当前实例账号与 Telegram 机器人",
        view().gap(px(7.0)).child(dynamic(move || {
            let s = config.get();
            let pending = code.get();
            let label = if let Some(b) = &s.binding {
                format!(
                    "已绑定 {} · 通知{}",
                    b.telegram_username.as_deref().unwrap_or("Telegram 账号"),
                    if b.notifications_enabled {
                        "开启"
                    } else {
                        "关闭"
                    }
                )
            } else if s.enabled {
                format!("@{} · 尚未绑定", s.bot_username)
            } else {
                s.problems.join("、")
            };
            view()
                .gap(px(6.0))
                .child(text(label).text_color(text_color()))
                .child(text(move || message.get()).text_color(muted()))
                .child(button_enabled(
                    "刷新绑定状态",
                    Btn::Secondary,
                    move || busy.get(),
                    move || load(false),
                ))
                .children(
                    (s.enabled && s.binding.is_none() && pending.is_none()).then(|| {
                        button_enabled(
                            "生成绑定码",
                            Btn::Primary,
                            move || busy.get(),
                            move || load(true),
                        )
                    }),
                )
                .children(s.binding.filter(|_| s.can_manage).map(|b| {
                    let enabled = b.notifications_enabled;
                    view()
                        .gap(px(5.))
                        .child(button_enabled(
                            if enabled {
                                "关闭 Telegram 通知"
                            } else {
                                "开启 Telegram 通知"
                            },
                            Btn::Secondary,
                            move || busy.get(),
                            move || manage(Some(!enabled)),
                        ))
                        .child(button_enabled(
                            if confirm_unbind.get() {
                                "确认解除本人绑定"
                            } else {
                                "解除绑定"
                            },
                            Btn::Secondary,
                            move || busy.get(),
                            move || {
                                if confirm_unbind.get_untracked() {
                                    manage(None);
                                } else {
                                    confirm_unbind.set(true);
                                }
                            },
                        ))
                        .children(confirm_unbind.get().then(|| {
                            button("取消", Btn::Secondary, move || confirm_unbind.set(false))
                        }))
                }))
                .children(pending.map(|c| {
                    view()
                        .gap(px(5.0))
                        .child(text(format!("绑定码 · {}", c.code)).text_color(text_color()))
                        .child(button(
                            "打开机器人并绑定",
                            Btn::Secondary,
                            move || {
                                if c.expires_at > crate::api_transport::now_ms() {
                                    let _answer = nsh_core::element::open_url(c.deep_link.clone());
                                }
                            },
                        ))
                }))
                .into_element()
        })),
    )
}
