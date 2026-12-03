#![windows_subsystem = "windows"]

use std::path::PathBuf;

/// Where settings, the local library and caches live.
///
/// Without an explicit directory the runner has no app bundle to take a name
/// from, so storage would stay in memory and every restart would lose the
/// local favorites/history. `MOONTV_DATA_DIR` keeps side-by-side test runs
/// apart; otherwise this is the user's roaming app data.
fn data_dir() -> Option<PathBuf> {
    if moontv_native::visual_preview::isolated() {
        return Some(moontv_native::visual_preview::data_dir());
    }
    if let Some(dir) = std::env::var_os("MOONTV_DATA_DIR").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(|base| PathBuf::from(base).join("MoonTVPlus").join("nsh"))
}

fn main() -> impl std::process::Termination {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    if !moontv_native::visual_preview::official() {
        moontv_native::media_server::start();
    }
    moontv_native::relay::start();
    nsh_platform_windows::run_app(
        nsh_platform_windows::AppSource::Rust(
            nsh_platform_windows::Root::of::<moontv_native::App>(),
        ),
        nsh_platform_windows::AppOptions {
            title: "MoonTVPlus".to_owned(),
            notifications: true,
            app_id: if moontv_native::visual_preview::modern_shell() {
                "org.moontvplus.desktop-nsh.appearance-trial"
            } else if moontv_native::visual_preview::isolated() {
                "org.moontvplus.desktop-nsh.visual-preview"
            } else {
                "org.moontvplus.desktop-nsh.p0"
            }
            .to_owned(),
            size: (1440, 900),
            appearance: nsh_core::platform::Appearance::Dark,
            background: moontv_native::visual_preview::background(),
            data_dir: data_dir(),
            ..Default::default()
        },
    )
}
