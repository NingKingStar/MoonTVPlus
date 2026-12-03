use super::*;
use crate::settings_sync::{self as sync, Data, Snapshot};
use nsh_core::storage::Storage;
use std::time::Duration;

#[derive(Default, Clone, PartialEq)]
struct SyncView {
    generation: u64,
    mode: String,
    remote: Option<Snapshot>,
    busy: bool,
    message: String,
}
fn view_state() -> Signal<SyncView> {
    global::<SyncView>()
}
fn key(profile: &str, field: &str) -> String {
    format!("moontv.nsh.sync.{profile}.{field}")
}
fn automatic(profile: &str) -> bool {
    Storage::get_item(&key(profile, "auto")).as_deref() == Some("true")
}
fn baseline(profile: &str) -> Option<Data> {
    Storage::get_item(&key(profile, "baseline")).and_then(|v| serde_json::from_str(&v).ok())
}
fn enabled_profile() -> Option<state::Session> {
    let owner = state::session().get_untracked();
    (owner.connected() && crate::api::sync_supported()).then_some(owner)
}
#[derive(Clone, Copy, PartialEq)]
enum Command {
    Compare,
    Backup,
    Restore,
    Auto,
}
fn run(action: Command) {
    let Some(s) = enabled_profile() else {
        return;
    };
    let ui = view_state();
    let current = ui.get_untracked();
    if current.busy && current.generation == s.generation {
        return;
    }
    let expected = current
        .remote
        .filter(|_| current.generation == s.generation);
    let local = sync::values(&state::settings().get_untracked());
    ui.update(|v| {
        if v.generation != s.generation {
            *v = Default::default();
        }
        v.generation = s.generation;
        v.busy = true;
        v.message = "正在核对实例…".into();
    });
    state::spawn_global(async move {
        let valid = || state::session().get_untracked().generation == s.generation;
        let result = async {
            let mode = sync::mode(&s.base, &s.token).await?;
            if !valid() {
                return Err(crate::api::ApiError::Unauthorized);
            }
            ui.update(|v| v.mode = mode.clone());
            if mode == "off" {
                return Ok((None, None, "当前实例已关闭设置同步".into()));
            }
            let remote = sync::pull(&s.base, &s.token).await?;
            if !valid() {
                return Err(crate::api::ApiError::Unauthorized);
            }
            if action == Command::Compare {
                return Ok((Some(remote), None, "已读取云端，可核对差异".into()));
            }
            if matches!(action, Command::Backup | Command::Restore)
                && expected.as_ref() != Some(&remote)
            {
                return Err(crate::api::ApiError::BadResponse(
                    "云端设置已变化，请先重新比较".into(),
                ));
            }
            let mut next = state::settings().get_untracked();
            if sync::values(&next) != local {
                return Err(crate::api::ApiError::BadResponse(
                    "请求期间本机设置已变化，请重新比较".into(),
                ));
            }
            let mut saved = remote;
            match action {
                Command::Backup => saved = sync::backup(&s.base, &s.token, &saved, &local).await?,
                Command::Restore => {
                    if saved.timestamp.is_none() {
                        return Err(crate::api::ApiError::BadResponse("云端还没有备份".into()));
                    }
                    sync::apply(&mut next, &saved.data)?;
                }
                Command::Auto => {
                    if mode != "auto" || !automatic(&s.profile) {
                        return Ok((Some(saved), None, "实例当前只允许手动同步".into()));
                    }
                    let base = baseline(&s.profile).ok_or_else(|| {
                        crate::api::ApiError::BadResponse(
                            "先手动备份或恢复一次，再开启自动同步".into(),
                        )
                    })?;
                    let merged = sync::merge(&base, &local, &saved.data).map_err(|keys| {
                        let _ = Storage::set_item(key(&s.profile, "auto"), "false");
                        crate::api::ApiError::BadResponse(format!(
                            "双方修改了 {} 项，已暂停自动同步。请选择备份或恢复。",
                            keys.len()
                        ))
                    })?;
                    sync::apply(&mut next, &merged)?;
                    if merged.iter().any(|(k, v)| saved.data.get(k) != Some(v)) {
                        saved = sync::backup(&s.base, &s.token, &saved, &merged).await?;
                    }
                }
                Command::Compare => unreachable!(),
            }
            Ok((
                Some(saved),
                Some(sync::values(&next)),
                "同步完成，已核对云端副本".into(),
            ))
        }
        .await;
        if !valid() {
            return;
        }
        ui.update(|v| v.busy = false);
        match result {
            Ok((remote, changes, message)) => {
                if let Some(changes) = changes {
                    if local != sync::values(&state::settings().get_untracked()) {
                        ui.update(|v| {
                            v.message = "同步期间本机设置已修改，已保留，请重新比较".into()
                        });
                        return;
                    }
                    state::update_settings(|s| {
                        let _ = sync::apply(s, &changes);
                    });
                    if let Ok(data) = serde_json::to_string(&changes) {
                        let _ = Storage::set_item(key(&s.profile, "baseline"), data);
                    }
                }
                ui.update(|v| {
                    v.remote = remote;
                    v.message = message;
                });
            }
            Err(e) => ui.update(|v| v.message = e.message()),
        }
    });
}
pub fn install() {
    set_interval(Duration::from_secs(45), || {
        if let Some(s) = enabled_profile()
            && automatic(&s.profile)
        {
            run(Command::Auto);
        }
    });
}
fn label(k: &str) -> &str {
    match k {
        "quickForwardSeconds" => "快速跳转秒数",
        "seekStepSeconds" => "方向键跳转秒数",
        "preferStrategy" => "测速策略",
        "preferMode" => "选源排序",
        "nextEpisodeDanmakuPreload" => "下一集弹幕预载",
        "danmakuTraditionalToSimplified" => "简体弹幕",
        "homeContinueWatchingEnabled" => "首页继续观看",
        _ => k,
    }
}
pub fn panel() -> AnyElement {
    let Some(owner) = enabled_profile() else {
        return view().into_element();
    };
    let profile = stored(owner.profile);
    let confirm = signal(None::<Command>);
    run(Command::Compare);
    view()
        .gap(px(6.0))
        .child(field_label("账号设置云同步"))
        .child(text("跨端同步播放跳转、选源、弹幕及首页继续观看偏好。").text_color(muted()))
        .child(dynamic(move || {
            let v = view_state().get();
            let mut body = view()
                .gap(px(6.0))
                .child(text(v.message).text_color(muted()))
                .child(button_enabled(
                    "比较本机与云端",
                    Btn::Secondary,
                    move || view_state().get().busy,
                    move || {
                        confirm.set(None);
                        run(Command::Compare);
                    },
                ));
            if let Some(snapshot) = v.remote {
                let local = sync::values(&state::settings().get());
                for (k, value) in &local {
                    if snapshot.data.get(k) != Some(value) {
                        body = body.child(
                            text(format!(
                                "{} · 本机 {} / 云端 {}",
                                label(k),
                                value,
                                snapshot.data.get(k).map(String::as_str).unwrap_or("未设置")
                            ))
                            .text_color(text_color()),
                        );
                    }
                }
                body = body.child(button_enabled(
                    "备份本机设置",
                    Btn::Secondary,
                    move || view_state().get().busy,
                    move || confirm.set(Some(Command::Backup)),
                ));
                if snapshot.timestamp.is_some() {
                    body = body.child(button_enabled(
                        "恢复云端设置",
                        Btn::Secondary,
                        move || view_state().get().busy,
                        move || confirm.set(Some(Command::Restore)),
                    ));
                }
                if v.mode == "auto" && baseline(&profile.get()).is_some() {
                    let on = automatic(&profile.get());
                    body = body.child(button_enabled(
                        if on {
                            "关闭自动同步"
                        } else {
                            "开启自动同步"
                        },
                        Btn::Secondary,
                        move || view_state().get().busy,
                        move || {
                            let _ = Storage::set_item(
                                key(&profile.get(), "auto"),
                                if on { "false" } else { "true" },
                            );
                            if !on {
                                run(Command::Auto)
                            } else {
                                view_state().update(|v| v.message = "已关闭本机自动同步".into());
                            }
                        },
                    ));
                }
            }
            body.into_element()
        }))
        .child(dynamic(move || {
            if let Some(cmd) = confirm.get() {
                view()
                    .flex_row()
                    .gap(px(6.0))
                    .child(button("确认所选方向", Btn::Primary, move || {
                        confirm.set(None);
                        run(cmd);
                    }))
                    .child(button("取消", Btn::Ghost, move || confirm.set(None)))
                    .into_element()
            } else {
                view().into_element()
            }
        }))
        .into_element()
}
