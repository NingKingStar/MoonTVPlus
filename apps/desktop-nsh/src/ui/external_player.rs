use crate::{
    state,
    ui::{
        theme::*,
        widgets::{Btn, button},
    },
};
use nsh_core::prelude::*;
use std::path::PathBuf;

fn player_path(name: &str) -> Option<PathBuf> {
    let paths: &[&str] = match name {
        "VLC" => &["VideoLAN/VLC/vlc.exe"],
        "PotPlayer" => &[
            "DAUM/PotPlayer/PotPlayerMini64.exe",
            "DAUM/PotPlayer/PotPlayerMini.exe",
        ],
        "mpv" => &["mpv/mpv.exe"],
        _ => return None,
    };
    for (var, subdir) in [
        ("ProgramW6432", ""),
        ("ProgramFiles", ""),
        ("ProgramFiles(x86)", ""),
        ("LOCALAPPDATA", "Programs"),
    ] {
        if let Some(dir) = std::env::var_os(var) {
            for rel in paths {
                let p = PathBuf::from(&dir).join(subdir).join(rel);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}
fn handoff(name: Option<&str>) {
    let Some(url) = crate::relay::external_url(&state::player().get_untracked().url()) else {
        state::toast("无法交接当前媒体地址", state::ToastTone::Error);
        return;
    };
    if let Some(name) = name {
        let Some(path) = player_path(name) else {
            state::toast(
                format!("在标准安装目录未找到 {name}，可复制链接后手动打开"),
                state::ToastTone::Info,
            );
            return;
        };
        match std::process::Command::new(path).arg(url).spawn() {
            Ok(_) => {
                if state::player().get_untracked().playing {
                    state::toggle_play();
                }
                state::toast(format!("已交给 {name}"), state::ToastTone::Success);
            }
            Err(_) => state::toast(format!("无法启动 {name}"), state::ToastTone::Error),
        }
    } else {
        nsh_core::element::set_clipboard(url);
        state::toast("已复制可播放链接", state::ToastTone::Success);
    }
}
pub fn controls() -> AnyElement {
    let open = signal(false);
    view()
        .gap(px(6.0))
        .child(button("外部播放", Btn::Secondary, move || {
            open.set(!open.get())
        }))
        .child(dynamic(move || {
            if !open.get() {
                return view().into_element();
            }
            view()
                .gap(px(6.0))
                .child(
                    text("受保护链接仅在本应用运行及当前登录期间有效，最长两小时。")
                        .text_color(muted())
                        .text_size(px(11.0)),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(5.0))
                        .child(button("复制链接", Btn::Secondary, || handoff(None)))
                        .children(
                            ["VLC", "mpv", "PotPlayer"].into_iter().map(|name| {
                                button(name, Btn::Secondary, move || handoff(Some(name)))
                            }),
                        ),
                )
                .into_element()
        }))
        .into_element()
}
