//! MoonTVPlus, rebuilt as a native NSH desktop app. No web view, Tauri,
//! KMP or copied client code: views and input are NSH, media is the native
//! Windows engine, and the HTTP API is new code over the existing contract.

pub mod account;
pub mod acg;
mod ad_rules;
pub mod admin;
pub mod admin_access;
pub mod admin_catalog;
pub mod admin_document;
pub mod admin_recovery;
pub mod admin_scripts;
pub mod ai_chat;
#[cfg(moontv_trial_media)]
pub mod anime4k;
pub mod api;
pub mod api_transport;
mod ass;
pub mod cast;
mod cast_media;
pub mod catalog_channels;
pub mod danmaku;
pub mod demo;
mod desktop_notifications;
pub mod discover;
pub mod display_capture;
pub mod episode_filter;
pub mod live;
pub mod logbook;
pub mod media_read;
pub mod media_route;
pub mod media_server;
#[cfg(moontv_trial_media)]
pub mod media_tracks;
pub mod model;
pub mod offline;
mod pgs;
pub mod probe;
pub mod quality;
pub mod relay;
pub mod result_filter;
pub mod room_peer;
pub mod rooms;
pub mod search_stream;
pub mod server_download;
pub mod session_store;
pub mod settings_sync;
pub mod source_browse;
pub mod source_speed;
pub mod state;
mod subtitles;
pub mod tv;
pub mod ui;
pub mod visual_preview;
pub mod voice;

use nsh_core::prelude::*;

#[component]
pub fn App() -> impl IntoElement {
    state::bootstrap();
    state::install_toast_timer();
    ui::pages::install_source_probes();
    state::install_login_worker();
    ui::shell::Shell::element(())
}
mod update;
