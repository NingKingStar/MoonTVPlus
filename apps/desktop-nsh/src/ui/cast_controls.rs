use super::*;
use crate::cast::{self, Command, Renderer};
thread_local! {static LEASE:std::cell::RefCell<Option<crate::cast_media::Lease>>=const{std::cell::RefCell::new(None)};}
#[derive(Default, Clone, PartialEq)]
struct Casting {
    rows: Vec<Renderer>,
    target: Option<Renderer>,
    active: Option<Renderer>,
    busy: bool,
    open: bool,
    status: String,
    version: u64,
}
fn state() -> Signal<Casting> {
    global::<Casting>()
}
pub fn reset() {
    LEASE.with_borrow_mut(|r| r.take());
    let previous = state().get_untracked();
    let v = previous.version;
    if let Some(target) = previous.active {
        state::spawn_global(async move {
            let _ = target.command(Command::Stop).await;
        });
    }
    state().set(Casting {
        version: v.wrapping_add(1),
        ..Default::default()
    });
}
fn search() {
    let v = state().get_untracked();
    if v.busy {
        return;
    }
    state().update(|s| {
        s.busy = true;
        s.status = "正在查找同一局域网的播放设备…".into();
    });
    state::spawn_global(async move {
        let result = cast::discover().await;
        if state().get_untracked().version != v.version {
            return;
        }
        state().update(|s| {
            s.busy = false;
            match result {
                Ok(rows) => {
                    s.status = format!("找到 {} 台设备", rows.len());
                    s.rows = rows;
                    if !s.rows.iter().any(|r| Some(r) == s.target.as_ref()) {
                        s.target = None;
                    }
                }
                Err(e) => s.status = e,
            }
        });
    });
}
fn send(cmd: Option<Command>) {
    let c = state().get_untracked();
    if c.busy {
        return;
    }
    let target = if cmd.is_some() {
        c.active.clone()
    } else {
        c.target.clone()
    };
    let Some(target) = target else { return };
    let player = state::player().get_untracked();
    let media = player.load_token;
    let mut lease = None;
    let command = if let Some(cmd) = cmd {
        cmd
    } else {
        let url = player.url();
        let s = match crate::cast_media::share(&url, target.ip) {
            Ok(s) => s,
            Err(e) => {
                state().update(|s| s.status = e);
                return;
            }
        };
        let cmd = Command::Load(s.url.clone());
        lease = Some(s);
        cmd
    };
    let load = lease.is_some();
    let stop = matches!(command, Command::Stop);
    state().update(|s| s.busy = true);
    state::spawn_global(async move {
        let result = target.command(command).await;
        if state().get_untracked().version != c.version {
            if result.is_ok() && load && state().get_untracked().active.as_ref() != Some(&target) {
                let _ = target.command(Command::Stop).await;
            }
            return;
        }
        state().update(|s| {
            s.busy = false;
            match result {
                Ok(msg) => {
                    if load {
                        LEASE.with_borrow_mut(|v| *v = lease);
                        s.active = Some(target.clone());
                        if state::player().get_untracked().load_token == media
                            && state::player().get_untracked().playing
                        {
                            state::toggle_play();
                        }
                    }
                    if stop {
                        LEASE.with_borrow_mut(|v| v.take());
                        s.active = None;
                    }
                    s.status = format!("{} · {msg}", target.name);
                }
                Err(e) => s.status = e,
            }
        });
    });
}
pub fn controls() -> AnyElement {
    let model = state();
    view()
        .gap(px(5.))
        .child(button("局域网投屏", Btn::Secondary, move || {
            model.update(|s| s.open = !s.open)
        }))
        .child(dynamic(move || {
            let s = model.get();
            if !s.open {
                return view().into_element();
            }
            let busy = s.busy;
            view()
                .gap(px(5.))
                .child(button_enabled(
                    "查找播放设备",
                    Btn::Secondary,
                    move || busy,
                    search,
                ))
                .children(s.rows.into_iter().map(|r| {
                    let selected = s.target.as_ref() == Some(&r);
                    button_enabled(
                        format!("{} · {}", r.name, r.ip),
                        if selected {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        move || busy,
                        move || model.update(|s| s.target = Some(r.clone())),
                    )
                }))
                .children(s.target.is_some().then(|| {
                    button_enabled(
                        "把当前集交给所选设备播放",
                        Btn::Primary,
                        move || busy || model.get().active.is_some(),
                        || send(None),
                    )
                }))
                .children(s.active.is_some().then(|| {
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(4.))
                        .children(
                            [
                                ("播放", Command::Play),
                                ("暂停", Command::Pause),
                                ("状态", Command::Status),
                                ("停止投屏", Command::Stop),
                            ]
                            .into_iter()
                            .map(|(label, cmd)| {
                                button_enabled(
                                    label,
                                    Btn::Secondary,
                                    move || busy,
                                    move || send(Some(cmd.clone())),
                                )
                            }),
                        )
                        .child(button_enabled(
                            "跳到本机进度",
                            Btn::Secondary,
                            move || busy,
                            || {
                                send(Some(Command::Seek(
                                    state::player().get_untracked().position as u64,
                                )))
                            },
                        ))
                }))
                .child(text(s.status).text_color(muted()))
                .into_element()
        }))
        .into_element()
}
